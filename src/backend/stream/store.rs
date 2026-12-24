//! The received samples in memory, with a fixed limit.
//!
//! The store keeps the raw samples of the last seconds, and blocks of 64 and
//! 256 frames that hold the first, lowest, highest and last sample. The blocks
//! of 256 frames go back 10 minutes. A chart thus never scans all raw samples.
//!
//! All positions are source frames on one time line: position / rate is the
//! time in seconds. A break separates two segments. No chunk and no block goes
//! across a break or a change of the descriptor.
//!
//! Finished chunks do not change and are shared by reference, so a
//! [`Snapshot`] is cheap, and it stays the same while new data comes in.
use super::protocol::{Data, Descriptor, Mode, SampleType};
use std::{collections::VecDeque, ops::Range, sync::Arc};

/// Frames in a raw chunk.
const CHUNK: u32 = 2048;
/// Blocks in a chunk of blocks.
const BLOCK_CHUNK: usize = 256;
/// Frames in a small and in a large block.
const FINE: u64 = 64;
const COARSE: u64 = 256;
/// The time that the large blocks go back, in seconds.
pub const BLOCK_SECONDS: f64 = 600.;
/// The limit for the raw samples, in bytes.
pub const MAX_RAW_BYTES: usize = 512 << 20;
/// Breaks and descriptor changes that are kept.
const MAX_MARKS: usize = 10_000;
/// The memory of a chunk that is not samples, in bytes (approximately).
const OVERHEAD: usize = 96;

/// What the frames of a stream contain.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub rate_hz: f64,
    /// Source frames for each received frame (N).
    pub step: u64,
    pub mode: Mode,
    /// The selected channels, in ascending order.
    pub channels: Vec<usize>,
    /// The type of the samples of each selected channel, as received.
    pub kinds: Vec<SampleType>,
}

impl Layout {
    pub fn new(descriptor: &Descriptor, mask: u32, step: u16, mode: Mode) -> Self {
        let channels: Vec<usize> = (0..descriptor.channels.len())
            .filter(|c| mask & 1 << c != 0)
            .collect();
        Self {
            rate_hz: f64::from(descriptor.source.rate_hz),
            step: step.into(),
            mode,
            kinds: channels
                .iter()
                .map(|c| descriptor.channels[*c].kind.sent(mode))
                .collect(),
            channels,
        }
    }
}

/// Why the time line has a break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// Frames are lost. `skipped` of them are lost in the device before the
    /// packets; the others were in the lost packets.
    Lost {
        packets: u32,
        frames: u64,
        skipped: u64,
    },
    /// DSHub subscribed again. `frames` is the number of frames between.
    Interrupted { frames: u64 },
    /// The index of the device went back. The length of the break comes from
    /// the clock of the host.
    Restarted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Break {
    /// The break goes from `from` to `to`.
    pub from: u64,
    pub to: u64,
    pub cause: Cause,
}

/// A part of the time line with one descriptor version.
#[derive(Debug, Clone, PartialEq)]
pub struct Era {
    /// The position of the first frame.
    pub start: u64,
    pub version: u8,
    /// `None` while the scale of these frames is not known.
    pub descriptor: Option<Arc<Descriptor>>,
}

/// Continuous raw frames of one segment and one era.
#[derive(Debug, Clone)]
struct Chunk {
    start: u64,
    frames: u32,
    /// The position where the segment starts.
    segment: u64,
    era: u64,
    words: Vec<u32>,
}

#[derive(Debug, Clone, Copy)]
struct Block {
    start: u64,
    frames: u32,
    segment: u64,
    era: u64,
}

/// Finished blocks. `words` has 4 words for each channel of each block: the
/// first, lowest, highest and last sample. A U32 channel holds flags, so in
/// place of the lowest and highest it has the AND and the OR of its samples.
#[derive(Debug, Clone, Default)]
struct Blocks {
    blocks: Vec<Block>,
    words: Vec<u32>,
}

/// A block in work.
#[derive(Debug, Clone)]
struct Open {
    block: Block,
    words: Vec<u32>,
}

/// Puts one more part into a first / low / high / last group.
fn merge(kind: SampleType, into: &mut [u32], part: [u32; 4]) {
    match kind {
        SampleType::I32 => {
            into[1] = (into[1] as i32).min(part[1] as i32) as u32;
            into[2] = (into[2] as i32).max(part[2] as i32) as u32;
        }
        // `min` and `max` ignore a sample that is not a number.
        SampleType::F32 => {
            into[1] = f32::from_bits(into[1])
                .min(f32::from_bits(part[1]))
                .to_bits();
            into[2] = f32::from_bits(into[2])
                .max(f32::from_bits(part[2]))
                .to_bits();
        }
        SampleType::U32 => {
            into[1] &= part[1];
            into[2] |= part[2];
        }
    }
    into[3] = part[3];
}

/// The first / low / high / last group of channel `c` in raw frames.
fn scan(kind: SampleType, words: &[u32], c: usize, channels: usize) -> [u32; 4] {
    let mut samples = words[c..].iter().step_by(channels).copied();
    let first = samples.next().unwrap_or(0);
    let (mut low, mut high, mut last) = (first, first, first);
    // One loop for each type, so that the type test is not in the loop.
    match kind {
        SampleType::I32 => {
            let (mut l, mut h) = (first as i32, first as i32);
            for w in samples {
                l = l.min(w as i32);
                h = h.max(w as i32);
                last = w;
            }
            (low, high) = (l as u32, h as u32);
        }
        SampleType::F32 => {
            let (mut l, mut h) = (f32::from_bits(first), f32::from_bits(first));
            for w in samples {
                l = l.min(f32::from_bits(w));
                h = h.max(f32::from_bits(w));
                last = w;
            }
            (low, high) = (l.to_bits(), h.to_bits());
        }
        SampleType::U32 => {
            for w in samples {
                low &= w;
                high |= w;
                last = w;
            }
        }
    }
    [first, low, high, last]
}

/// One level of blocks: the finished ones, and the one in work.
#[derive(Debug, Clone, Default)]
struct Level {
    chunks: VecDeque<Arc<Blocks>>,
    open: Option<Open>,
    count: usize,
}

impl Level {
    /// Finishes the block in work and returns it.
    fn close(&mut self) -> Option<Open> {
        let open = self.open.take()?;
        if self
            .chunks
            .back()
            .is_none_or(|b| b.blocks.len() >= BLOCK_CHUNK)
        {
            if let Some(last) = self.chunks.back_mut().map(Arc::make_mut) {
                last.words.shrink_to_fit();
                last.blocks.shrink_to_fit();
            }
            self.chunks.push_back(Arc::default());
        }
        let last = Arc::make_mut(self.chunks.back_mut().expect("the last chunk"));
        last.blocks.push(open.block);
        last.words.extend_from_slice(&open.words);
        self.count += 1;
        Some(open)
    }
    /// Drops the oldest chunks above `limit` blocks.
    fn trim(&mut self, limit: usize) {
        while let Some(first) = self.chunks.front().map(|b| b.blocks.len()) {
            if self.count - first < limit || self.chunks.len() == 1 {
                break;
            }
            self.count -= first;
            self.chunks.pop_front();
        }
    }
    fn bytes(&self) -> usize {
        self.chunks
            .iter()
            .map(|b| b.words.len() * 4 + std::mem::size_of_val(&b.blocks[..]) + OVERHEAD)
            .sum()
    }
}

/// The limits, calculated from the layout.
#[derive(Debug, Clone, Copy)]
struct Limits {
    raw_bytes: usize,
    fine: usize,
    coarse: usize,
}

pub struct Store {
    layout: Arc<Layout>,
    raw: VecDeque<Arc<Chunk>>,
    raw_bytes: usize,
    fine: Level,
    coarse: Level,
    /// The eras. The first one has the number `first_era`.
    eras: VecDeque<Era>,
    first_era: u64,
    breaks: Arc<VecDeque<Break>>,
    /// The newest descriptor, also if no frame uses it yet.
    descriptor: Option<Arc<Descriptor>>,
    limits: Limits,
    /// The position after the newest frame.
    end: u64,
    segment: u64,
    /// Position = index + shift (with a wrap).
    shift: u64,
    /// A new era starts with the next frame.
    new_era: bool,
    /// Counts the changes that make older columns wrong.
    revision: u64,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            layout: Arc::new(Layout {
                rate_hz: 1.,
                step: 1,
                mode: Mode::Pick,
                channels: vec![],
                kinds: vec![],
            }),
            raw: VecDeque::new(),
            raw_bytes: 0,
            fine: Level::default(),
            coarse: Level::default(),
            eras: VecDeque::new(),
            first_era: 0,
            breaks: Arc::default(),
            descriptor: None,
            limits: Limits {
                raw_bytes: 0,
                fine: 0,
                coarse: 0,
            },
            end: 0,
            segment: 0,
            shift: 0,
            new_era: true,
            revision: 0,
        }
    }
}

impl Store {
    /// Drops all data and starts a stream with this layout.
    pub fn reset(&mut self, layout: Layout, descriptor: Arc<Descriptor>, raw_seconds: f64) {
        let frames = layout.rate_hz / layout.step as f64;
        let frame_bytes = layout.channels.len() * 4;
        let raw_bytes = (raw_seconds * frames * frame_bytes as f64) as usize;
        let raw_bytes = raw_bytes.clamp(CHUNK as usize * frame_bytes, MAX_RAW_BYTES);
        let raw_frames = raw_bytes / frame_bytes.max(1);
        *self = Self {
            limits: Limits {
                raw_bytes,
                fine: raw_frames / FINE as usize + 2,
                coarse: (BLOCK_SECONDS * frames / COARSE as f64) as usize + 2,
            },
            layout: Arc::new(layout),
            descriptor: Some(descriptor),
            revision: self.revision + 1,
            ..Self::default()
        };
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// A SUBSCRIBE started a new stream: the descriptor version of the next
    /// packet can have a new meaning, also if its number is the same.
    pub fn resubscribed(&mut self, descriptor: Arc<Descriptor>) {
        self.descriptor = Some(descriptor);
        self.new_era = true;
    }

    /// True if data with this descriptor has the same layout as the data here.
    pub fn fits(&self, descriptor: &Descriptor) -> bool {
        let layout = &*self.layout;
        f64::from(descriptor.source.rate_hz) == layout.rate_hz
            && layout.channels.iter().zip(&layout.kinds).all(|(c, kind)| {
                descriptor
                    .channels
                    .get(*c)
                    .is_some_and(|c| c.kind.sent(layout.mode) == *kind)
            })
    }

    /// A DESCRIBE reply. It gives the scale of the newest frames, if it has
    /// their version. Returns false if the data has a new layout: the caller
    /// must then use `reset`.
    #[must_use]
    pub fn describe(&mut self, descriptor: Arc<Descriptor>) -> bool {
        if !self.fits(&descriptor) {
            return false;
        }
        if let Some(era) = self.eras.back_mut().filter(|_| !self.new_era) {
            if era.descriptor.is_none() && era.version == descriptor.source.descriptor_version {
                era.descriptor = Some(descriptor.clone());
                self.revision += 1;
            }
        }
        self.descriptor = Some(descriptor);
        true
    }

    /// True if the scale of the newest frames is not known.
    pub fn needs_descriptor(&self) -> bool {
        self.eras.back().is_some_and(|e| e.descriptor.is_none())
    }

    /// Adds the frames of a packet. `cause` tells why they do not continue the
    /// frames before. The store calculates the frames of an interruption, and
    /// it finds an index that went back. `elapsed` is the time since the last packet, in seconds:
    /// it gives the length of the break if the index went back.
    pub fn push(&mut self, data: &Data, cause: Option<Cause>, elapsed: f64) {
        let step = self.layout.step;
        let channels = self.layout.channels.len();
        if data.channels() != channels || u64::from(data.decimation) != step {
            return;
        }
        let mut start = data.first_index.wrapping_add(self.shift);
        let empty = self.eras.is_empty();
        let mut cause = cause;
        if !empty && (start < self.end || cause == Some(Cause::Restarted)) {
            cause = Some(Cause::Restarted);
            let pause = (elapsed.max(0.) * self.layout.rate_hz) as u64;
            start = self.end + pause.max(1).div_ceil(step) * step;
            self.shift = start.wrapping_sub(data.first_index);
        }
        if let Some(Cause::Interrupted { frames }) = &mut cause {
            *frames = start - self.end.min(start);
        }
        if empty || cause.is_some() || start != self.end {
            self.close_blocks();
            if !empty {
                let breaks = Arc::make_mut(&mut self.breaks);
                breaks.push_back(Break {
                    from: self.end,
                    to: start,
                    cause: cause.unwrap_or(Cause::Interrupted {
                        frames: start - self.end,
                    }),
                });
                if breaks.len() > MAX_MARKS {
                    breaks.pop_front();
                }
            }
            self.segment = start;
        }
        let version = data.descriptor_version;
        if self.new_era || self.eras.back().is_none_or(|e| e.version != version) {
            self.close_blocks();
            self.new_era = false;
            self.eras.push_back(Era {
                start,
                version,
                descriptor: self
                    .descriptor
                    .clone()
                    .filter(|d| d.source.descriptor_version == version),
            });
        }
        let era = self.first_era + self.eras.len() as u64 - 1;
        let words: Vec<u32> = data.words().collect();
        self.push_raw(start, era, &words);
        self.push_blocks(start, era, &words);
        self.end = start + u64::from(data.frames) * step;
        self.trim();
    }

    fn push_raw(&mut self, mut start: u64, era: u64, mut words: &[u32]) {
        let channels = self.layout.channels.len();
        while !words.is_empty() {
            let fits = self.raw.back().is_some_and(|c| {
                c.frames < CHUNK
                    && c.era == era
                    && c.segment == self.segment
                    && c.start + u64::from(c.frames) * self.layout.step == start
            });
            if !fits {
                if let Some(last) = self.raw.back_mut() {
                    // A finished chunk gives its spare memory back.
                    if last.words.capacity() > last.words.len() {
                        Arc::make_mut(last).words.shrink_to_fit();
                    }
                }
                self.raw_bytes += OVERHEAD;
                self.raw.push_back(Arc::new(Chunk {
                    start,
                    frames: 0,
                    segment: self.segment,
                    era,
                    words: vec![],
                }));
            }
            let chunk = Arc::make_mut(self.raw.back_mut().expect("the last chunk"));
            let count = ((CHUNK - chunk.frames) as usize).min(words.len() / channels);
            let (now, rest) = words.split_at(count * channels);
            chunk.words.extend_from_slice(now);
            chunk.frames += count as u32;
            self.raw_bytes += now.len() * 4;
            start += count as u64 * self.layout.step;
            words = rest;
        }
    }

    fn push_blocks(&mut self, mut start: u64, era: u64, mut words: &[u32]) {
        let layout = self.layout.clone();
        let channels = layout.channels.len();
        let size = FINE * layout.step;
        while !words.is_empty() {
            let cell = start / size;
            if self
                .fine
                .open
                .as_ref()
                .is_some_and(|o| o.block.start / size != cell)
            {
                self.close_fine();
            }
            // The frames that are in the same cell.
            let count = ((cell + 1) * size - start).div_ceil(layout.step) as usize;
            let count = count.min(words.len() / channels);
            let (now, rest) = words.split_at(count * channels);
            let open = self.fine.open.get_or_insert_with(|| Open {
                block: Block {
                    start,
                    frames: 0,
                    segment: self.segment,
                    era,
                },
                words: vec![],
            });
            for (c, kind) in layout.kinds.iter().enumerate() {
                let part = scan(*kind, now, c, channels);
                if open.block.frames == 0 {
                    open.words.extend(part);
                } else {
                    merge(*kind, &mut open.words[c * 4..c * 4 + 4], part);
                }
            }
            open.block.frames += count as u32;
            start += count as u64 * layout.step;
            words = rest;
        }
    }

    /// Finishes the small block, and puts it into the large block.
    fn close_fine(&mut self) {
        let Some(fine) = self.fine.close() else {
            return;
        };
        let size = COARSE * self.layout.step;
        let cell = fine.block.start / size;
        if self
            .coarse
            .open
            .as_ref()
            .is_some_and(|o| o.block.start / size != cell)
        {
            self.coarse.close();
        }
        match &mut self.coarse.open {
            None => self.coarse.open = Some(fine),
            Some(open) => {
                open.block.frames += fine.block.frames;
                for (c, kind) in self.layout.kinds.iter().enumerate() {
                    let at = c * 4..c * 4 + 4;
                    let part = fine.words[at.clone()].try_into().expect("4 words");
                    merge(*kind, &mut open.words[at], part);
                }
            }
        }
    }

    fn close_blocks(&mut self) {
        self.close_fine();
        self.coarse.close();
    }

    fn trim(&mut self) {
        while self.raw_bytes > self.limits.raw_bytes && self.raw.len() > 1 {
            if let Some(chunk) = self.raw.pop_front() {
                self.raw_bytes -= chunk.words.len() * 4 + OVERHEAD;
            }
        }
        self.fine.trim(self.limits.fine);
        self.coarse.trim(self.limits.coarse);
        let oldest = self.oldest();
        if self.breaks.front().is_some_and(|b| b.to < oldest) {
            let breaks = Arc::make_mut(&mut self.breaks);
            while breaks.front().is_some_and(|b| b.to < oldest) {
                breaks.pop_front();
            }
        }
        while self.eras.len() > MAX_MARKS || self.eras.get(1).is_some_and(|e| e.start <= oldest) {
            self.eras.pop_front();
            self.first_era += 1;
        }
    }

    fn oldest(&self) -> u64 {
        let raw = self.raw.front().map(|c| c.start);
        let coarse = self.coarse.chunks.front().and_then(|b| b.blocks.first());
        raw.into_iter()
            .chain(coarse.map(|b| b.start))
            .min()
            .unwrap_or(self.end)
    }

    /// The memory of the samples and the blocks, in bytes.
    pub fn bytes(&self) -> usize {
        self.raw_bytes + self.fine.bytes() + self.coarse.bytes()
    }

    /// The present data. Later data does not change it.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            layout: self.layout.clone(),
            raw: self.raw.clone(),
            fine: self.fine.chunks.clone(),
            coarse: self.coarse.chunks.clone(),
            eras: self.eras.clone(),
            first_era: self.first_era,
            breaks: self.breaks.clone(),
            oldest: self.oldest(),
            end: self.end,
            revision: self.revision,
        }
    }
}

/// The data of the store at one moment.
#[derive(Clone)]
pub struct Snapshot {
    pub layout: Arc<Layout>,
    raw: VecDeque<Arc<Chunk>>,
    fine: VecDeque<Arc<Blocks>>,
    coarse: VecDeque<Arc<Blocks>>,
    eras: VecDeque<Era>,
    first_era: u64,
    pub breaks: Arc<VecDeque<Break>>,
    /// The position of the oldest frame, as raw samples or in a block.
    pub oldest: u64,
    /// The position after the newest frame.
    pub end: u64,
    revision: u64,
}

/// The samples of one channel in one column of a chart, in engineering
/// values. For a U32 channel, `low` is the AND and `high` is the OR of the
/// raw samples: a bit that is set in `low` was always high, and a bit that is
/// not set in `high` was always low.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    /// The column has the positions from `cell` × width.
    pub cell: u64,
    /// The position of the first sample.
    pub at: u64,
    /// No break between this column and the one before it.
    pub joined: bool,
    pub first: f64,
    pub low: f64,
    pub high: f64,
    pub last: f64,
}

/// A part of the data in a column: raw frames or one block.
struct Part<'a> {
    start: u64,
    end: u64,
    segment: u64,
    era: u64,
    words: &'a [u32],
    block: bool,
}

fn find_block(chunks: &VecDeque<Arc<Blocks>>, at: u64) -> Option<(&Block, &[u32])> {
    let chunk = chunks.partition_point(|b| b.blocks.last().is_none_or(|b| b.start < at));
    let blocks = chunks.get(chunk)?;
    let i = blocks.blocks.partition_point(|b| b.start < at);
    let size = blocks.words.len() / blocks.blocks.len();
    Some((
        blocks.blocks.get(i)?,
        &blocks.words[i * size..(i + 1) * size],
    ))
}

impl Snapshot {
    /// The position of the oldest raw sample.
    pub fn raw_start(&self) -> u64 {
        self.raw.front().map_or(self.end, |c| c.start)
    }

    /// The descriptor of the frames at `position`, if the scale is known.
    pub fn descriptor(&self, position: u64) -> Option<&Arc<Descriptor>> {
        let i = self.eras.partition_point(|e| e.start <= position);
        self.eras.get(i.checked_sub(1)?)?.descriptor.as_ref()
    }

    /// The newest descriptor that is known.
    pub fn newest_descriptor(&self) -> Option<&Arc<Descriptor>> {
        self.eras.iter().rev().find_map(|e| e.descriptor.as_ref())
    }

    /// Changes when a new time line starts.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The parts of the time line with an unknown scale.
    pub fn unknown_scale(&self) -> impl Iterator<Item = Range<u64>> + '_ {
        let ends = self.eras.iter().skip(1).map(|e| e.start).chain([self.end]);
        self.eras
            .iter()
            .zip(ends)
            .filter(|(era, _)| era.descriptor.is_none())
            .map(|(era, end)| era.start..end)
    }

    /// The width of a column, in positions, for about `wanted` positions in
    /// each column and a view that starts at `from`. Where only blocks are
    /// left, a column has whole blocks.
    pub fn column_width(&self, wanted: f64, from: u64) -> u64 {
        let step = self.layout.step;
        let width = (wanted.max(1.).round() as u64).max(step);
        if from >= self.raw_start() || self.oldest >= self.raw_start() {
            return width;
        }
        width.next_multiple_of(COARSE * step)
    }

    /// The next part of the data in `range`: the largest finished block that
    /// starts at the position and ends in the range, or else raw frames.
    fn part(&self, range: Range<u64>) -> Option<Part<'_>> {
        let step = self.layout.step;
        let mut at = range.start;
        let i = self
            .raw
            .partition_point(|c| c.start + u64::from(c.frames) * step <= at);
        let raw = self.raw.get(i);
        if at < self.raw_start() {
            // Only large blocks are left here.
            if let Some((b, words)) = find_block(&self.coarse, at) {
                if b.start < self.raw_start() {
                    return (b.start < range.end).then(|| Part {
                        start: b.start,
                        end: b.start + u64::from(b.frames) * step,
                        segment: b.segment,
                        era: b.era,
                        words,
                        block: true,
                    });
                }
            }
        }
        let chunk = raw?;
        // The first frame at or after the position. A column can start
        // between two frames.
        let skip = at.saturating_sub(chunk.start).div_ceil(step);
        at = chunk.start + skip * step;
        if skip >= u64::from(chunk.frames) {
            return self
                .part(at..range.end.max(at))
                .filter(|p| p.start < range.end);
        }
        if at >= range.end {
            return None;
        }
        for level in [&self.coarse, &self.fine] {
            if let Some((b, words)) = find_block(level, at) {
                let end = b.start + u64::from(b.frames) * step;
                if b.start == at && end <= range.end {
                    return Some(Part {
                        start: at,
                        end,
                        segment: b.segment,
                        era: b.era,
                        words,
                        block: true,
                    });
                }
            }
        }
        // Raw frames up to the next small block.
        let stop = (at / (FINE * step) + 1) * FINE * step;
        let frames = (stop.min(range.end) - at)
            .div_ceil(step)
            .min(u64::from(chunk.frames) - skip);
        let channels = self.layout.channels.len();
        let first = skip as usize * channels;
        Some(Part {
            start: at,
            end: at + frames * step,
            segment: chunk.segment,
            era: chunk.era,
            words: &chunk.words[first..first + frames as usize * channels],
            block: false,
        })
    }

    /// Calculates the columns `cells` and adds them to `out`, which has one
    /// list for each channel. A column with no data is left out.
    fn reduce(&self, width: u64, cells: Range<u64>, out: &mut [VecDeque<Column>]) {
        let channels = self.layout.channels.len();
        let mut values = vec![[0f64; 4]; channels];
        let mut at = cells.start * width;
        let end = cells.end * width;
        while let Some(next) = self.part(at..end).map(|p| p.start) {
            // Columns with no data are skipped in one step.
            let cell = next / width;
            let stop = (cell + 1) * width;
            let mut used = None;
            at = next;
            while let Some(part) = self.part(at..stop) {
                at = part.end;
                let Some(era) = part
                    .era
                    .checked_sub(self.first_era)
                    .and_then(|i| self.eras.get(i as usize).map(|e| (i as usize, e)))
                else {
                    continue;
                };
                let Some(descriptor) = &era.1.descriptor else {
                    continue;
                };
                if used.is_none() {
                    // The part continues the frames before it, if it is not
                    // the start of the segment, and if those frames show.
                    let after_unknown = era.1.start == part.start
                        && era.0 > 0
                        && self.eras[era.0 - 1].descriptor.is_none();
                    used = Some((part.start, part.start > part.segment && !after_unknown));
                    values.fill([f64::NAN; 4]);
                }
                for (c, value) in values.iter_mut().enumerate() {
                    let kind = self.layout.kinds[c];
                    let group = if part.block {
                        part.words[c * 4..c * 4 + 4].try_into().expect("4 words")
                    } else {
                        scan(kind, part.words, c, channels)
                    };
                    let channel = &descriptor.channels[self.layout.channels[c]];
                    add(
                        kind,
                        channel.scale.into(),
                        channel.offset.into(),
                        group,
                        value,
                    );
                }
            }
            if let Some((first_at, joined)) = used {
                for (out, [first, low, high, last]) in out.iter_mut().zip(&values) {
                    out.push_back(Column {
                        cell,
                        at: first_at,
                        joined,
                        first: *first,
                        low: *low,
                        high: *high,
                        last: *last,
                    });
                }
            }
            at = at.max(stop);
        }
    }
}

/// Puts a group of raw words into a column, in engineering values. A column
/// with no part yet has the first value NaN and the last value NaN.
fn add(kind: SampleType, scale: f64, offset: f64, group: [u32; 4], into: &mut [f64; 4]) {
    if kind == SampleType::U32 {
        let group = group.map(f64::from);
        if into[3].is_nan() {
            *into = group;
        } else {
            into[1] = f64::from(into[1] as u32 & group[1] as u32);
            into[2] = f64::from(into[2] as u32 | group[2] as u32);
            into[3] = group[3];
        }
        return;
    }
    let [first, a, b, last] = group.map(|w| {
        let raw = match kind {
            SampleType::I32 => f64::from(w as i32),
            _ => f64::from(f32::from_bits(w)),
        };
        raw * scale + offset
    });
    // `min` and `max` ignore NaN. A negative scale changes low and high.
    let empty = into.iter().all(|v| v.is_nan());
    if empty {
        into[0] = first;
    }
    into[1] = into[1].min(a).min(b);
    into[2] = into[2].max(a).max(b);
    into[3] = last;
}

/// The columns of a view. Finished columns do not change, so each frame
/// calculates only the new ones.
#[derive(Default)]
pub struct Columns {
    key: Option<(u64, u64)>,
    /// The cells that are in `columns`. The last ones can be unfinished.
    cells: Range<u64>,
    /// The cells before this one are finished.
    finished: u64,
    /// One list for each channel.
    pub columns: Vec<VecDeque<Column>>,
}

impl Columns {
    /// Makes the columns with the cells `cells`, each `width` positions wide.
    pub fn update(&mut self, data: &Snapshot, width: u64, cells: Range<u64>) {
        let width = width.max(1);
        let key = Some((data.revision, width));
        let continues = self.key == key
            && cells.start >= self.cells.start
            && cells.start <= self.finished
            && cells.end >= self.finished;
        if !continues {
            self.key = key;
            self.finished = cells.start;
            self.columns = vec![VecDeque::new(); data.layout.channels.len()];
        }
        for list in &mut self.columns {
            while list.back().is_some_and(|c| c.cell >= self.finished) {
                list.pop_back();
            }
            while list.front().is_some_and(|c| c.cell < cells.start) {
                list.pop_front();
            }
        }
        data.reduce(width, self.finished..cells.end, &mut self.columns);
        self.finished = (data.end / width).clamp(cells.start, cells.end);
        self.cells = cells;
    }
}

#[cfg(test)]
mod tests {
    use super::super::protocol::{testing, Channel, Message, Source, SourceState};
    use super::*;

    /// Three channels: I32 with a negative scale, F32, and U32.
    fn descriptor(version: u8, scale: f32) -> Arc<Descriptor> {
        let channel = |name: &str, kind, scale| Channel {
            name: name.into(),
            unit: String::new(),
            kind,
            scale,
            offset: 0.5,
        };
        Arc::new(Descriptor {
            source: Source {
                id: 1,
                name: "TEST".into(),
                channels: 3,
                descriptor_version: version,
                state: SourceState::Running,
                rate_hz: 48_000.,
            },
            channels: vec![
                channel("A", SampleType::I32, scale),
                channel("B", SampleType::F32, 2.),
                channel("C", SampleType::U32, 1.),
            ],
        })
    }

    struct Random(u64);
    impl Random {
        fn next(&mut self, below: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 8) % below
        }
    }

    fn sample(i: u64, c: usize) -> u32 {
        let x = (i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as u32 % 20_001;
        match c {
            0 => (x as i32 - 10_000) as u32,
            // Some samples are not numbers.
            1 if x < 50 => f32::NAN.to_bits(),
            1 => (x as f32 * 0.25 - 100.).to_bits(),
            _ => 1 << (x % 5) | 1 << 8,
        }
    }

    fn store(raw_seconds: f64, step: u16) -> Store {
        let mut s = Store::default();
        let d = descriptor(0, -0.1);
        s.reset(Layout::new(&d, 7, step, Mode::Pick), d, raw_seconds);
        s
    }

    fn push(s: &mut Store, index: u64, frames: u16, version: u8, cause: Option<Cause>) {
        let step = s.layout.step;
        let words =
            (0..u64::from(frames)).flat_map(|k| (0..3).map(move |c| sample(index + k * step, c)));
        let bytes = testing::packet(version, 7, step as u16, 0, index, words);
        match super::super::protocol::decode(&bytes) {
            Ok(Message::Data(d)) => s.push(&d, cause, 0.01),
            other => panic!("{other:?}"),
        }
    }

    const LOST: Option<Cause> = Some(Cause::Lost {
        packets: 1,
        frames: 0,
        skipped: 0,
    });

    /// Checks each column against a scan of all samples. `parts` has the
    /// received frames: first index, frames, scale of channel 0.
    fn check(data: &Snapshot, width: u64, cells: Range<u64>, parts: &[(u64, u64, Option<f64>)]) {
        let step = data.layout.step;
        let mut columns = Columns::default();
        columns.update(data, width, cells.clone());
        let mut expected: Vec<Vec<(u64, [f64; 4])>> = vec![vec![]; 3];
        let mut flags = vec![];
        for &(first, frames, scale) in parts {
            let Some(scale) = scale else { continue };
            for i in (0..frames).map(|k| first + k * step) {
                let cell = i / width;
                if !cells.contains(&cell) {
                    continue;
                }
                for (c, list) in expected.iter_mut().enumerate().take(2) {
                    let word = sample(i, c);
                    let value = match c {
                        0 => f64::from(word as i32) * scale + 0.5,
                        _ => f64::from(f32::from_bits(word)) * 2. + 0.5,
                    };
                    match list.last_mut().filter(|(at, _)| *at == cell) {
                        Some((_, v)) => {
                            v[1] = v[1].min(value);
                            v[2] = v[2].max(value);
                            v[3] = value;
                        }
                        None => list.push((cell, [value; 4])),
                    }
                }
                let word = sample(i, 2);
                match flags.last_mut() {
                    Some((at, and, or)) if *at == cell => {
                        *and &= word;
                        *or |= word;
                    }
                    _ => flags.push((cell, word, word)),
                }
            }
        }
        for (c, expected) in expected.iter().enumerate().take(2) {
            let cells: Vec<u64> = columns.columns[c].iter().map(|c| c.cell).collect();
            assert_eq!(cells, expected.iter().map(|e| e.0).collect::<Vec<_>>());
            for (column, (_, [_, low, high, last])) in columns.columns[c].iter().zip(expected) {
                let same = |a: f64, b: f64| a == b || a.is_nan() && b.is_nan();
                assert!(
                    same(column.low, *low) && same(column.high, *high) && same(column.last, *last),
                    "{column:?}: {low} {high} {last}"
                );
            }
        }
        assert_eq!(columns.columns[2].len(), flags.len());
        for (column, (_, and, or)) in columns.columns[2].iter().zip(flags) {
            assert_eq!(
                [column.low, column.high],
                [f64::from(and), f64::from(or)],
                "{column:?}"
            );
        }
    }

    #[test]
    fn columns_agree_with_a_scan_of_all_samples() {
        let mut random = Random(11);
        for step in [1u16, 10] {
            // All data stays as raw samples, so each width is permitted.
            let mut s = store(60., step);
            let step = u64::from(step);
            let mut parts = vec![];
            let mut index = 12_345;
            let (mut version, mut scale) = (0, Some(f64::from(-0.1f32)));
            for _ in 0..1500 {
                let frames = 1 + random.next(200);
                let mut cause = None;
                if random.next(20) == 0 {
                    index += 1 + random.next(5000);
                    cause = LOST;
                }
                if random.next(100) == 0 {
                    // A change with a DESCRIBE reply, or with no reply.
                    version += 1;
                    let new = 0.01 * f32::from(version);
                    scale = (random.next(3) > 0).then_some(f64::from(new));
                    if scale.is_some() {
                        assert!(s.describe(descriptor(version, new)));
                    }
                }
                push(&mut s, index, frames as u16, version, cause);
                parts.push((index, frames, scale));
                index += frames * step;
            }
            let data = s.snapshot();
            assert_eq!((data.oldest, data.end), (12_345, index));
            assert_eq!(data.raw_start(), 12_345);
            for width in [1, 7, 64, 100, 533, 4096, 10_007] {
                let width = width * step;
                // At a wide view, all cells. Else some cells in the middle.
                let first = if width < 500 { index / 2 / width } else { 0 };
                check(
                    &data,
                    width,
                    first..(first + 1000).min(index / width + 1),
                    &parts,
                );
            }
        }
    }

    #[test]
    fn old_data_comes_from_the_blocks() {
        // 0.2 s of raw data; 4 s of stream.
        let mut s = store(0.2, 1);
        let mut parts = vec![];
        let mut index = 1000;
        for k in 0..2000u64 {
            let cause = (k % 500 == 499).then(|| {
                index += 777;
                LOST.unwrap()
            });
            push(&mut s, index, 97, 0, cause);
            parts.push((index, 97, Some(f64::from(-0.1f32))));
            index += 97;
        }
        let data = s.snapshot();
        assert_eq!(data.oldest, 1000);
        assert!(data.raw_start() > data.end - 14_000);
        assert_eq!(data.column_width(533., data.raw_start()), 533);
        let width = data.column_width(533., 0);
        assert_eq!(width, 768);
        check(&data, width, 0..index / width + 1, &parts);
    }

    #[test]
    fn finished_columns_are_the_same_as_new_ones() {
        let mut s = store(30., 1);
        let mut random = Random(5);
        let mut kept = Columns::default();
        let mut index = 0;
        for _ in 0..300 {
            for _ in 0..random.next(30) {
                let gap = random.next(40) == 0;
                index += if gap { random.next(3000) + 1 } else { 0 };
                push(&mut s, index, 22, 0, LOST.filter(|_| gap));
                index += 22;
            }
            let data = s.snapshot();
            let cells = (index / 53).saturating_sub(500)..index / 53 + 1;
            kept.update(&data, 53, cells.clone());
            let mut new = Columns::default();
            new.update(&data, 53, cells);
            assert_eq!(format!("{:?}", kept.columns), format!("{:?}", new.columns));
        }
    }

    #[test]
    fn a_line_stops_at_a_break_only() {
        let mut s = store(30., 1);
        push(&mut s, 0, 1000, 0, None);
        push(&mut s, 1000, 1000, 0, None);
        push(&mut s, 3000, 1000, 0, LOST);
        let mut columns = Columns::default();
        columns.update(&s.snapshot(), 100, 0..40);
        let breaks: Vec<u64> = columns.columns[0]
            .iter()
            .filter(|c| !c.joined)
            .map(|c| c.cell)
            .collect();
        assert_eq!(breaks, [0, 30]);
        assert_eq!(columns.columns[0].len(), 30);
        let data = s.snapshot();
        let only = data.breaks.iter().collect::<Vec<_>>();
        assert_eq!((only.len(), only[0].from, only[0].to), (1, 2000, 3000));
    }

    #[test]
    fn a_late_descriptor_gives_the_scale_of_the_frames_before_it() {
        let mut s = store(30., 1);
        push(&mut s, 0, 100, 0, None);
        push(&mut s, 100, 100, 1, None);
        assert!(s.needs_descriptor());
        let data = s.snapshot();
        assert_eq!(data.unknown_scale().next(), Some(100..200));
        assert_eq!(data.unknown_scale().count(), 1);
        let mut columns = Columns::default();
        columns.update(&data, 50, 0..4);
        assert_eq!(columns.columns[0].len(), 2, "no value with a wrong scale");
        assert!(s.describe(descriptor(1, 3.)));
        assert!(!s.needs_descriptor());
        columns.update(&s.snapshot(), 50, 0..4);
        assert_eq!(columns.columns[0].len(), 4);
        let scale = f64::from(-0.1f32);
        check(
            &s.snapshot(),
            50,
            0..4,
            &[(0, 100, Some(scale)), (100, 100, Some(3.))],
        );
        // Two changes with one reply: the first one stays unknown.
        push(&mut s, 200, 100, 2, None);
        push(&mut s, 300, 100, 3, None);
        assert!(s.describe(descriptor(3, 5.)));
        let data = s.snapshot();
        assert_eq!(data.unknown_scale().next(), Some(200..300));
        assert_eq!(data.unknown_scale().count(), 1);
        columns.update(&data, 50, 0..8);
        let shown: Vec<_> = columns.columns[0]
            .iter()
            .map(|c| (c.cell, c.joined))
            .collect();
        assert_eq!(shown[3..], [(3, true), (6, false), (7, true)]);
        // A new layout needs a new start.
        let mut other = (*descriptor(4, 1.)).clone();
        other.source.rate_hz = 1000.;
        assert!(!s.describe(Arc::new(other)));
    }

    #[test]
    fn an_index_that_goes_back_starts_after_the_old_data() {
        let mut s = store(30., 1);
        push(&mut s, 50_000, 100, 0, None);
        s.resubscribed(descriptor(0, 9.));
        push(&mut s, 10, 100, 0, Some(Cause::Interrupted { frames: 0 }));
        push(&mut s, 110, 100, 0, None);
        let data = s.snapshot();
        assert_eq!(data.breaks.len(), 1);
        assert_eq!(data.breaks[0].cause, Cause::Restarted);
        // 10 ms at 48 kHz.
        assert_eq!((data.breaks[0].from, data.breaks[0].to), (50_100, 50_580));
        assert_eq!(data.end, 50_780);
        // The version number is the same, but the descriptor is a new one.
        assert_eq!(data.descriptor(50_099).unwrap().channels[0].scale, -0.1);
        assert_eq!(data.descriptor(50_580).unwrap().channels[0].scale, 9.);
    }

    #[test]
    fn memory_has_a_limit_and_a_paused_view_does_not_change() {
        // 1 s of raw data: 576 kB. All blocks of 10 min do not fill here.
        let mut s = store(1., 1);
        let limit = 48_000 * 12 + 40 * OVERHEAD;
        let mut index = 0;
        let mut paused = None;
        for k in 0..20_000u64 {
            // Many breaks make many small chunks and blocks.
            let gap = k % 50 == 0;
            index += if gap { 5 } else { 0 };
            push(&mut s, index, 22, 0, LOST.filter(|_| gap));
            index += 22;
            assert!(s.raw_bytes <= limit, "{} bytes", s.raw_bytes);
            if k == 5000 {
                let data = s.snapshot();
                let mut columns = Columns::default();
                columns.update(&data, 64, data.raw_start() / 64 + 1..data.end / 64 + 1);
                paused = Some((data, format!("{:?}", columns.columns)));
            }
        }
        let real: usize = s.raw.iter().map(|c| c.words.len() * 4 + OVERHEAD).sum();
        assert_eq!(s.raw_bytes, real);
        assert!(s.fine.count <= s.limits.fine + 2 * BLOCK_CHUNK);
        let (data, before) = paused.unwrap();
        assert!(data.end < s.snapshot().raw_start());
        let mut columns = Columns::default();
        columns.update(&data, 64, data.raw_start() / 64 + 1..data.end / 64 + 1);
        assert_eq!(format!("{:?}", columns.columns), before);
    }

    /// Run in a release build:
    /// `cargo test --locked --release --lib -- --ignored --nocapture stream_store_speed`.
    #[test]
    #[ignore = "speed test: run in a release build"]
    fn stream_store_speed() {
        use std::time::Instant;
        let mut d = (*descriptor(0, 1.)).clone();
        d.source.channels = 16;
        d.channels = (0..16)
            .map(|c| {
                d.channels[if c < 8 {
                    0
                } else if c < 15 {
                    1
                } else {
                    2
                }]
                .clone()
            })
            .collect();
        let d = Arc::new(d);
        let mut s = Store::default();
        s.reset(Layout::new(&d, 0xFFFF, 1, Mode::Pick), d, 30.);
        let packets: Vec<_> = (0..2182u64 * 40)
            .map(|p| {
                let words = (0..22 * 16).map(|k| sample(p * 22 + k, 0) & 0x3FFF_FFFF);
                testing::packet(0, 0xFFFF, 1, 0, p * 22, words)
            })
            .collect();
        let started = Instant::now();
        for p in &packets {
            if let Ok(Message::Data(p)) = super::super::protocol::decode(p) {
                s.push(&p, None, 0.);
            }
        }
        let each = started.elapsed() / 40;
        println!("receive: {each:?} for each second of stream");
        println!("memory: {} bytes after 40 s", s.bytes());
        let started = Instant::now();
        let data = s.snapshot();
        println!("snapshot: {:?}", started.elapsed());
        for seconds in [0.1, 1., 2., 10., 30.] {
            let from = data.end - (seconds * 48_000.) as u64;
            let width = data.column_width(seconds * 48_000. / 900., from);
            let cells = from / width..data.end / width + 1;
            let mut columns = Columns::default();
            let started = Instant::now();
            columns.update(&data, width, cells.clone());
            let all = started.elapsed();
            columns.finished = columns.finished.saturating_sub(4);
            let started = Instant::now();
            columns.update(&data, width, cells);
            println!(
                "window {seconds} s: all columns {all:?}, the next frame {:?}",
                started.elapsed()
            );
        }
        assert!(cfg!(debug_assertions) || each.as_millis() < 40);
    }
}
