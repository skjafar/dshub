//! Recordings of the stream: the writer thread, the two formats, and the
//! conversion of a raw recording to CSV.
//!
//! A raw file has the DESCRIBE replies and the data packets as received:
//! `DSRAW001`, the start time (u64, microseconds since 1970), then records of
//! a u16 length and one datagram. The first record is a DESCRIBE reply. Each
//! later reply is in the file too: after a change of the description, and
//! after each new subscription, because the sequence then starts again.
//!
//! The CSV of a direct recording and of a conversion come from the same code,
//! [`Csv`], which reads these datagrams.
use super::protocol::{decode, Data, Descriptor, Message, Mode, SampleType};
use std::{
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, MutexGuard,
    },
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

const MAGIC: &[u8; 8] = b"DSRAW001";
/// The writer looks at the disk and writes its buffer after this time.
const CHECK: Duration = Duration::from_secs(1);
/// The most data that waits for its description, in bytes. After this, its
/// scale stays unknown.
const WAITING: usize = 8 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Raw,
    Csv,
}
impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Raw => "dsraw",
            Self::Csv => "csv",
        }
    }
}

type Create = Box<dyn FnMut(&Path) -> io::Result<Box<dyn Write>> + Send>;
type Free = Box<dyn FnMut(&Path) -> io::Result<u64> + Send>;

/// The disk and its limits. The tests use a slow or a full one.
pub struct Disk {
    /// Makes a new file. A file that exists is an error.
    pub create: Create,
    /// The free space of a folder, in bytes.
    pub free: Free,
    /// The recording stops below this free space, in bytes.
    pub least_free: u64,
    /// The most data that waits for the disk, in bytes.
    pub queue: usize,
}
impl Default for Disk {
    fn default() -> Self {
        Self {
            create: Box::new(|path| {
                let file = std::fs::File::create_new(path)?;
                Ok(Box::new(file) as Box<dyn Write>)
            }),
            free: Box::new(|folder| fs4::available_space(folder)),
            least_free: 1_000_000_000,
            queue: 32 << 20,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Outcome {
    #[default]
    Running,
    Done,
    /// The conversion was cancelled, and its files are deleted.
    Cancelled,
    Failed(String),
}

/// What the interface shows of a recording or a conversion.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub outcome: Outcome,
    /// The files. A CSV has more than one if the channels, the units or the
    /// rate change.
    pub files: Vec<PathBuf>,
    /// The size of the files, in bytes.
    pub bytes: u64,
    pub packets: u64,
    /// Packets that are not in the file, because the disk was too slow.
    pub dropped: u64,
    /// The free space of the disk, in bytes.
    pub free: Option<u64>,
    /// The part of the raw file that is converted, 0 to 1.
    pub part: f32,
    /// The end of the raw file is damaged. All records before it are used.
    pub damaged: bool,
}
type Shared = Arc<Mutex<Progress>>;

fn lock(progress: &Shared) -> MutexGuard<'_, Progress> {
    progress.lock().unwrap_or_else(|e| e.into_inner())
}

/// The files of one recording or conversion.
struct Files {
    disk: Disk,
    path: PathBuf,
    progress: Shared,
    checked: Option<Instant>,
}
impl Files {
    /// File 1 has the name of the recording, and the next ones get a number.
    fn create(&mut self) -> io::Result<BufWriter<Box<dyn Write>>> {
        let count = lock(&self.progress).files.len();
        let mut path = self.path.clone();
        if count > 0 {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let extension = path.extension().unwrap_or_default().to_string_lossy();
            path = path.with_file_name(format!("{stem}-{}.{extension}", count + 1));
        }
        let file = (self.disk.create)(&path)?;
        lock(&self.progress).files.push(path);
        Ok(BufWriter::with_capacity(256 << 10, file))
    }

    /// Looks at the free space, at most one time in each [`CHECK`]. Returns
    /// true if it is time to write the buffer to the file.
    fn check(&mut self) -> io::Result<bool> {
        if self.checked.is_some_and(|t| t.elapsed() < CHECK) {
            return Ok(false);
        }
        self.checked = Some(Instant::now());
        let folder = self.path.parent().unwrap_or(Path::new("."));
        // Some network disks do not tell their free space. A full disk then
        // gives a write error.
        let free = (self.disk.free)(folder).ok();
        lock(&self.progress).free = free;
        match free {
            Some(free) if free < self.disk.least_free => Err(io::Error::new(
                io::ErrorKind::StorageFull,
                format!(
                    "the disk has less than {:.1} GB of free space",
                    self.disk.least_free as f64 / 1e9
                ),
            )),
            _ => Ok(true),
        }
    }
}

/// One of the two formats. It gets each datagram in sequence.
enum Sink {
    Raw(BufWriter<Box<dyn Write>>),
    Csv(Box<Csv>),
}
impl Sink {
    fn new(format: Format, files: &mut Files) -> io::Result<Self> {
        Ok(match format {
            Format::Raw => {
                let mut out = files.create()?;
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
                let start = now.map_or(0, |t| t.as_micros() as u64);
                out.write_all(MAGIC)?;
                out.write_all(&start.to_le_bytes())?;
                lock(&files.progress).bytes += 16;
                Self::Raw(out)
            }
            Format::Csv => Self::Csv(Box::default()),
        })
    }
    fn write(&mut self, datagram: &[u8], files: &mut Files) -> io::Result<()> {
        match self {
            Self::Raw(out) => {
                let length = u16::try_from(datagram.len()).map_err(io::Error::other)?;
                out.write_all(&length.to_le_bytes())?;
                out.write_all(datagram)?;
                lock(&files.progress).bytes += 2 + u64::from(length);
                Ok(())
            }
            Self::Csv(csv) => csv.datagram(datagram, files),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Raw(out) => out.flush(),
            Self::Csv(csv) => csv.out.as_mut().map_or(Ok(()), Write::flush),
        }
    }
    fn finish(&mut self, files: &mut Files) -> io::Result<()> {
        if let Self::Csv(csv) = self {
            csv.finish(files)?;
        }
        self.flush()
    }
}

/// What must stay the same in one CSV file.
#[derive(Debug, Clone, PartialEq)]
struct Table {
    mask: u32,
    decimation: u16,
    mode: Mode,
    rate: f32,
    /// The name, the unit and the sent type of each column.
    columns: Vec<(String, String, SampleType)>,
}
impl Table {
    /// `None` if the description does not have all channels of the data.
    fn new(data: &Data, descriptor: &Descriptor) -> Option<Self> {
        let columns = selected(data.mask)
            .map(|c| {
                let c = descriptor.channels.get(c)?;
                Some((c.name.clone(), c.unit.clone(), c.kind.sent(data.mode)))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            mask: data.mask,
            decimation: data.decimation,
            mode: data.mode,
            rate: descriptor.source.rate_hz,
            columns,
        })
    }
}

fn selected(mask: u32) -> impl Iterator<Item = usize> {
    (0..32).filter(move |c| mask & 1 << c != 0)
}

/// Writes datagrams as CSV: `index`, `time_s`, and one column for each channel.
///
/// If the scale of a frame is not known, its values stay empty.
#[derive(Default)]
struct Csv {
    out: Option<BufWriter<Box<dyn Write>>>,
    table: Option<Table>,
    /// The newest DESCRIBE reply.
    newest: Option<Descriptor>,
    /// The version of the last data, and its description, if it is known.
    era: Option<(u8, Option<Descriptor>)>,
    /// Data packets with no known description.
    waiting: Vec<Vec<u8>>,
    waiting_bytes: usize,
    sequence: u32,
    text: Vec<u8>,
}
impl Csv {
    fn datagram(&mut self, datagram: &[u8], files: &mut Files) -> io::Result<()> {
        match decode(datagram) {
            Ok(Message::Descriptor(descriptor)) => {
                if let Some((version, known)) = &mut self.era {
                    // The data that waits gets its description only when the
                    // next packet shows that this is not a new subscription.
                    if *version == descriptor.source.descriptor_version && known.is_some() {
                        *known = Some(descriptor.clone());
                    }
                }
                self.newest = Some(descriptor);
                Ok(())
            }
            Ok(Message::Data(data)) => self.data(&data, datagram, files),
            _ => Ok(()),
        }
    }

    /// The newest description, if it is for this version.
    fn description(&self, version: u8) -> Option<Descriptor> {
        self.newest
            .clone()
            .filter(|d| d.source.descriptor_version == version)
    }

    fn data(&mut self, data: &Data, datagram: &[u8], files: &mut Files) -> io::Result<()> {
        let version = data.descriptor_version;
        let restarted = data.sequence.wrapping_sub(self.sequence) > u32::MAX / 2;
        self.sequence = data.sequence;
        if !self.waiting.is_empty() {
            if restarted {
                // The present description is from the new subscription.
                self.release(None, files)?;
                self.era = None;
            } else {
                self.resolve(files)?;
            }
        }
        if self.era.as_ref().is_none_or(|(v, _)| *v != version) {
            self.release(None, files)?;
            self.era = Some((version, self.description(version)));
        }
        match &self.era {
            Some((_, Some(descriptor))) => {
                let descriptor = descriptor.clone();
                self.rows(data, Some(&descriptor), files)
            }
            _ => {
                self.waiting_bytes += datagram.len();
                self.waiting.push(datagram.to_vec());
                if self.waiting_bytes > WAITING {
                    self.release(None, files)?;
                }
                Ok(())
            }
        }
    }

    /// Writes the data that waits, if its description is here now.
    fn resolve(&mut self, files: &mut Files) -> io::Result<()> {
        if let Some((version, None)) = self.era {
            if let Some(descriptor) = self.description(version) {
                self.release(Some(&descriptor), files)?;
                self.era = Some((version, Some(descriptor)));
            }
        }
        Ok(())
    }

    fn release(&mut self, descriptor: Option<&Descriptor>, files: &mut Files) -> io::Result<()> {
        self.waiting_bytes = 0;
        for datagram in std::mem::take(&mut self.waiting) {
            if let Ok(Message::Data(data)) = decode(&datagram) {
                self.rows(&data, descriptor, files)?;
            }
        }
        Ok(())
    }

    fn finish(&mut self, files: &mut Files) -> io::Result<()> {
        self.resolve(files)?;
        self.release(None, files)
    }

    /// Writes one row for each frame. `None`: the scale is not known.
    fn rows(
        &mut self,
        data: &Data,
        descriptor: Option<&Descriptor>,
        files: &mut Files,
    ) -> io::Result<()> {
        let table = descriptor.and_then(|d| Table::new(data, d));
        let known = table.is_some();
        self.text.clear();
        if (known && table != self.table) || self.table.is_none() {
            // With no description at all, the names of the columns are not
            // known. The first record of a file is a description.
            let table = table.or_else(|| Table::new(data, self.newest.as_ref()?));
            let Some(table) = table else {
                return Err(io::Error::other(
                    "the data has no description of its channels",
                ));
            };
            if let Some(mut out) = self.out.take() {
                out.flush()?;
            }
            self.out = Some(files.create()?);
            self.text.extend(b"index,time_s");
            for (name, unit, _) in &table.columns {
                let title = match unit.as_str() {
                    "" => name.clone(),
                    unit => format!("{name} ({unit})"),
                };
                let title = title.replace('"', "\"\"");
                write!(self.text, ",\"{title}\"")?;
            }
            self.text.push(b'\n');
            self.table = Some(table);
        }
        let rate = self.table.as_ref().map_or(1., |t| f64::from(t.rate));
        let scales: Vec<(SampleType, f64, f64)> = match descriptor.filter(|_| known) {
            Some(d) => selected(data.mask)
                .filter_map(|c| d.channels.get(c))
                .map(|c| {
                    let kind = c.kind.sent(data.mode);
                    (kind, f64::from(c.scale), f64::from(c.offset))
                })
                .collect(),
            None => vec![],
        };
        let mut words = data.words();
        for frame in 0..u64::from(data.frames) {
            let index = data.first_index + frame * u64::from(data.decimation);
            write!(self.text, "{index},{:.9}", index as f64 / rate)?;
            if known {
                for ((kind, scale, offset), word) in scales.iter().zip(&mut words) {
                    self.text.push(b',');
                    value(&mut self.text, *kind, word, *scale, *offset)?;
                }
            } else {
                let columns = self.table.as_ref().map_or(0, |t| t.columns.len());
                self.text.extend(std::iter::repeat_n(b',', columns));
            }
            self.text.push(b'\n');
        }
        if let Some(out) = &mut self.out {
            out.write_all(&self.text)?;
        }
        lock(&files.progress).bytes += self.text.len() as u64;
        Ok(())
    }
}

/// One value in engineering units, with no more digits than it has.
fn value(
    out: &mut Vec<u8>,
    kind: SampleType,
    word: u32,
    scale: f64,
    offset: f64,
) -> io::Result<()> {
    let raw = match kind {
        SampleType::U32 => return write!(out, "{word}"),
        SampleType::I32 => f64::from(word as i32),
        SampleType::F32 => f64::from(f32::from_bits(word)),
    };
    let value = raw * scale + offset;
    // An f32 has 24 bits. A large integer has more, and keeps all of them.
    if kind == SampleType::I32 && raw.abs() >= f64::from(1 << 22) {
        write!(out, "{value}")
    } else {
        write!(out, "{}", value as f32)
    }
}

/// A recording. It ends when this is dropped, and the thread then writes the
/// data that still waits.
pub struct Recorder {
    queue: mpsc::Sender<Vec<u8>>,
    waiting: Arc<AtomicUsize>,
    limit: usize,
    handle: Recording,
}

/// The interface keeps this to see a recording until its file is complete.
#[derive(Clone)]
pub struct Recording {
    progress: Shared,
    pub started: Instant,
}
impl Recording {
    pub fn progress(&self) -> Progress {
        lock(&self.progress).clone()
    }
    pub fn running(&self) -> bool {
        lock(&self.progress).outcome == Outcome::Running
    }
}

impl Recorder {
    /// Starts the writer. All work with the disk is in its thread.
    pub fn new(path: PathBuf, format: Format, disk: Disk) -> Self {
        let (queue, inbox) = mpsc::channel::<Vec<u8>>();
        let waiting = Arc::new(AtomicUsize::new(0));
        let limit = disk.queue;
        let progress = Shared::default();
        let files = Files {
            disk,
            path,
            progress: progress.clone(),
            checked: None,
        };
        let taken = waiting.clone();
        let result = progress.clone();
        let thread = std::thread::Builder::new()
            .name("stream-record".into())
            .spawn(move || {
                let outcome = match write_all(files, format, inbox, &taken) {
                    Ok(()) => Outcome::Done,
                    Err(e) => Outcome::Failed(e.to_string()),
                };
                lock(&result).outcome = outcome;
            });
        if let Err(e) = thread {
            lock(&progress).outcome = Outcome::Failed(e.to_string());
        }
        Self {
            queue,
            waiting,
            limit,
            handle: Recording {
                progress,
                started: Instant::now(),
            },
        }
    }
    pub fn handle(&self) -> Recording {
        self.handle.clone()
    }
    /// Records a data packet. It never waits: with a full queue, the packet is
    /// counted as dropped. Returns false if the recording ended with an error.
    pub fn data(&self, datagram: &[u8]) -> bool {
        if self.waiting.load(Ordering::Relaxed) + datagram.len() > self.limit {
            lock(&self.handle.progress).dropped += 1;
            return self.handle.running();
        }
        self.send(datagram)
    }
    /// Records a DESCRIBE reply. Without it, the data after it has no scale,
    /// so it does not obey the limit of the queue. It is small.
    pub fn description(&self, datagram: &[u8]) -> bool {
        self.send(datagram)
    }
    fn send(&self, datagram: &[u8]) -> bool {
        self.waiting.fetch_add(datagram.len(), Ordering::Relaxed);
        self.queue.send(datagram.to_vec()).is_ok()
    }
}

fn write_all(
    mut files: Files,
    format: Format,
    inbox: mpsc::Receiver<Vec<u8>>,
    waiting: &AtomicUsize,
) -> io::Result<()> {
    if let Some(folder) = files.path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    files.check()?;
    let mut sink = Sink::new(format, &mut files)?;
    loop {
        match inbox.recv_timeout(CHECK) {
            Ok(datagram) => {
                sink.write(&datagram, &mut files)?;
                waiting.fetch_sub(datagram.len(), Ordering::Relaxed);
                if matches!(decode(&datagram), Ok(Message::Data(_))) {
                    lock(&files.progress).packets += 1;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return sink.finish(&mut files),
        }
        match files.check() {
            Ok(true) => sink.flush()?,
            Ok(false) => {}
            Err(e) => {
                // The data until now is complete in the file.
                sink.finish(&mut files)?;
                return Err(e);
            }
        }
    }
}

/// Reads the records of a raw file.
struct RawFile<R> {
    input: R,
    /// Bytes that are read.
    read: u64,
}
impl<R: BufRead> RawFile<R> {
    fn open(mut input: R) -> io::Result<Self> {
        let mut head = [0; 16];
        let complete = input.read_exact(&mut head).is_ok();
        if !complete || head[..8] != *MAGIC {
            return Err(io::Error::other("this is not a raw recording of a stream"));
        }
        Ok(Self { input, read: 16 })
    }
    /// Reads the next record into `datagram`. Returns `Ok(None)` at the end,
    /// and `Ok(Some(false))` if the record is not complete or not correct.
    fn next(&mut self, datagram: &mut Vec<u8>) -> io::Result<Option<bool>> {
        if self.input.fill_buf()?.is_empty() {
            return Ok(None);
        }
        datagram.clear();
        (&mut self.input).take(2).read_to_end(datagram)?;
        let Some(length) = datagram.first_chunk().map(|b| u16::from_le_bytes(*b)) else {
            return Ok(Some(false));
        };
        datagram.clear();
        (&mut self.input)
            .take(length.into())
            .read_to_end(datagram)?;
        self.read += 2 + datagram.len() as u64;
        Ok(Some(
            datagram.len() == usize::from(length) && decode(datagram).is_ok(),
        ))
    }
}

/// The conversion of a raw file to CSV, in its own thread.
pub struct Conversion {
    progress: Shared,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}
impl Conversion {
    /// The CSV gets the name of the raw file and is in the same folder.
    pub fn new(from: PathBuf, disk: Disk) -> Self {
        let progress = Shared::default();
        let cancel = Arc::new(AtomicBool::new(false));
        let (result, stop) = (progress.clone(), cancel.clone());
        let thread = std::thread::Builder::new()
            .name("stream-convert".into())
            .spawn(move || {
                let outcome = match convert(&from, disk, &result, &stop) {
                    Ok(true) => Outcome::Done,
                    Ok(false) => Outcome::Cancelled,
                    Err(e) => Outcome::Failed(e.to_string()),
                };
                if outcome != Outcome::Done {
                    // Only the files that this conversion made.
                    for file in std::mem::take(&mut lock(&result).files) {
                        let _ = std::fs::remove_file(file);
                    }
                }
                lock(&result).outcome = outcome;
            });
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(e) => {
                lock(&progress).outcome = Outcome::Failed(e.to_string());
                None
            }
        };
        Self {
            progress,
            cancel,
            thread,
        }
    }
    pub fn progress(&self) -> Progress {
        lock(&self.progress).clone()
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
/// A conversion that is not complete leaves no file.
impl Drop for Conversion {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn convert(from: &Path, disk: Disk, progress: &Shared, cancel: &AtomicBool) -> io::Result<bool> {
    let input = std::fs::File::open(from)?;
    let size = input.metadata()?.len().max(1);
    let mut input = RawFile::open(BufReader::with_capacity(256 << 10, input))?;
    let mut files = Files {
        disk,
        path: from.with_extension(Format::Csv.extension()),
        progress: progress.clone(),
        checked: None,
    };
    let mut sink = Sink::new(Format::Csv, &mut files)?;
    let mut datagram = vec![];
    while let Some(correct) = input.next(&mut datagram)? {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false);
        }
        if !correct {
            lock(progress).damaged = true;
            break;
        }
        sink.write(&datagram, &mut files)?;
        files.check()?;
        let mut progress = lock(progress);
        progress.packets += u64::from(matches!(decode(&datagram), Ok(Message::Data(_))));
        progress.part = (input.read as f64 / size as f64) as f32;
    }
    sink.finish(&mut files)?;
    if lock(progress).files.is_empty() {
        return Err(io::Error::other("the recording has no data"));
    }
    Ok(true)
}
