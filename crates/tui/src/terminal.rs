//! The terminal: its start and end, and the output.
//!
//! The output is paced. After each part, the program asks the terminal for
//! its status. The time to the reply shows how fast the link is, and each
//! part is small enough for it. So no old pictures wait in the link, and the
//! reaction to a key comes first.
use crate::text::unsafe_char;
use ratatui::{
    backend::{Backend, CrosstermBackend},
    buffer::{Buffer, Cell},
    crossterm::{cursor, event, execute, queue, terminal},
    layout::Rect,
};
use std::{
    collections::VecDeque,
    io::Write,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// The terminal is in the state of this program, not of the shell.
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn start() -> std::io::Result<()> {
    terminal::enable_raw_mode()?;
    ACTIVE.store(true, Ordering::SeqCst);
    execute!(
        std::io::stdout(),
        terminal::EnterAlternateScreen,
        event::EnableBracketedPaste,
        cursor::Hide
    )
}

/// Makes the terminal normal. It does nothing the second time.
pub fn restore() {
    if !ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    let mut bytes = vec![];
    let _ = queue!(
        bytes,
        ratatui::crossterm::style::ResetColor,
        event::DisableBracketedPaste,
        terminal::LeaveAlternateScreen,
        cursor::Show
    );
    // Replies and keys that came late must not go to the shell.
    // SAFETY: the calls use only the open file 0.
    #[cfg(unix)]
    unsafe {
        libc::tcflush(0, libc::TCIFLUSH);
    }
    write(&bytes);
    let _ = terminal::disable_raw_mode();
}

/// Writes without the lock of `stdout`: the writer thread can hold it while a
/// terminal that does not read stops it.
#[cfg(unix)]
fn write(mut bytes: &[u8]) {
    while !bytes.is_empty() {
        // SAFETY: the slice is valid for its full length.
        let n = unsafe { libc::write(1, bytes.as_ptr().cast(), bytes.len()) };
        if n > 0 {
            bytes = &bytes[n as usize..];
        } else if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return;
        }
    }
}
#[cfg(not(unix))]
fn write(bytes: &[u8]) {
    let _ = std::io::stdout().write_all(bytes);
    let _ = std::io::stdout().flush();
}

/// Asks the terminal for its status; the reply is `ESC [ 0 n`.
const REQUEST: &[u8] = b"\x1b[5n";
/// The longest time that one part keeps the link busy, in s.
const PART: f64 = 0.025;
/// About the bytes that SSH and TCP add to one part.
const OVERHEAD: usize = 90;
/// The most parts that wait for a reply on a link with no delay.
const PARTS: usize = 3;
/// The speed before the first queue, in bytes each second.
const START: f64 = 60_000.;
/// So long, the program stays below a speed that made a queue.
const HOLD: Duration = Duration::from_secs(120);
/// The longest time that the first picture waits for the first reply.
const FIRST: Duration = Duration::from_millis(600);
/// A terminal that does not reply must not stop the drawing.
const LATE: Duration = Duration::from_secs(3);

/// The speed of the link to the terminal. The replies show if a queue grows:
/// the program sends faster while there is none, and slower when there is one.
struct Link {
    waiting: VecDeque<(Instant, usize)>,
    /// The delay of the link without a queue, in s.
    shortest: f64,
    /// The bytes and the time of the largest part.
    largest: (usize, f64),
    /// Bytes each second.
    rate: f64,
    /// The last change of the speed. Only later parts show its effect.
    changed: Instant,
    /// The parts since then: their number, their bytes and the shortest queue.
    seen: (usize, usize, f64),
    /// The first reply since then, and the bytes of the parts after it.
    busy: (Option<Instant>, usize),
    next: Instant,
    replied: bool,
    /// A speed that made no queue, and the time of the last queue.
    limit: Option<(f64, Instant)>,
    /// The terminal does not answer status requests, so there is no pacing.
    silent: bool,
}
impl Link {
    fn new(silent: bool, now: Instant) -> Self {
        Self {
            waiting: VecDeque::new(),
            shortest: f64::MAX,
            largest: (0, 0.),
            rate: START,
            changed: now,
            seen: (0, 0, f64::MAX),
            busy: (None, 0),
            next: now,
            replied: false,
            limit: None,
            silent,
        }
    }
    /// So many parts can wait for a reply: the delay, and a short queue.
    fn most(&self) -> usize {
        let delay = if self.replied { self.shortest } else { 0. };
        ((delay / PART * 1.1) as usize + PARTS).min(100)
    }
    fn next(&self) -> Instant {
        match self.waiting.front() {
            Some((sent, _)) if self.waiting.len() >= self.most() => self.next.max(*sent + LATE),
            _ => self.next,
        }
    }
    fn open(&mut self, now: Instant) -> bool {
        while self.waiting.front().is_some_and(|w| now - w.0 > LATE) {
            self.waiting.pop_front();
            self.silent |= !self.replied;
        }
        self.silent || (self.waiting.len() < self.most() && now >= self.next)
    }
    /// The bytes of one part.
    fn part(&self) -> usize {
        if self.silent {
            return usize::MAX;
        }
        ((self.rate * PART) as usize).max(150)
    }
    fn time(&self, bytes: usize) -> f64 {
        (bytes + OVERHEAD) as f64 / self.rate
    }
    fn sent(&mut self, bytes: usize, now: Instant) {
        self.waiting.push_back((now, bytes));
        self.next = now + Duration::from_secs_f64(self.time(bytes).min(1.));
    }
    fn reply(&mut self, now: Instant) {
        if !self.replied {
            // The first picture waits for this reply.
            self.replied = true;
            self.next = now;
        }
        let Some((sent, bytes)) = self.waiting.pop_front() else {
            return;
        };
        let time = (now - sent).as_secs_f64();
        if bytes > self.largest.0 {
            self.largest = (bytes, time);
        }
        if time < self.shortest || self.largest == (bytes, time) {
            // The largest part gives the first estimate, and again when the
            // delay is shorter than it seemed.
            self.shortest = self.shortest.min(time);
            let (bytes, time) = self.largest;
            if bytes >= 1000 && time > self.shortest {
                let rate = (bytes + OVERHEAD) as f64 / (time - self.shortest);
                self.set(self.rate.min(rate), now);
            }
        }
        if sent < self.changed {
            return;
        }
        let queue = time - self.shortest - self.time(bytes);
        match self.busy.0 {
            Some(_) => self.busy.1 += bytes + OVERHEAD,
            None => self.busy.0 = Some(now),
        }
        self.seen.0 += 1;
        self.seen.1 += bytes + OVERHEAD;
        self.seen.2 = self.seen.2.min(queue);
        let length = (now - self.changed).as_secs_f64() - self.shortest;
        if length < 0.1 || self.seen.0 < 3 {
            return;
        }
        let (_, sum, queue) = self.seen;
        if queue > 0.012 {
            // The queue is gone before one delay ends.
            let delay = self.shortest.max(0.1);
            // While there is a queue, the replies come with the speed of the
            // link.
            let since = self.busy.0.map_or(0., |at| (now - at).as_secs_f64());
            let speed = self.busy.1 as f64 / since.max(0.03);
            self.limit = Some(((speed * 0.93).max(self.rate * 0.93), now));
            self.set(self.rate * (delay / (delay + queue * 2.)).max(0.5), now);
        } else if queue < 0.01 && sum as f64 > self.rate * length * 0.5 {
            // Without enough data, a missing queue shows nothing.
            let rate = match self.limit {
                // The first queue shows the speed of the link.
                None => self.rate * 2.,
                Some((limit, at)) if now - at < HOLD => {
                    (self.rate * 1.05).min(limit.max(self.rate))
                }
                Some(_) => self.rate * 1.05,
            };
            self.set(rate, now);
        } else {
            self.set(self.rate, now);
        }
    }
    fn set(&mut self, rate: f64, now: Instant) {
        self.rate = rate.clamp(500., 1e7);
        self.changed = now;
        self.seen = (0, 0, f64::MAX);
        self.busy = (None, 0);
    }
}

/// The picture that the terminal has, and the picture that it must get.
pub struct Screen {
    shown: Buffer,
    wanted: Buffer,
    /// The cells that a key changed: they go out first.
    first: Vec<usize>,
    /// The first part after a key does not wait for the link.
    urgent: bool,
    /// The start of the next part of a large picture.
    place: usize,
    /// Cells are different.
    rest: bool,
    /// The writer thread is busy.
    writing: bool,
    clear: bool,
    link: Link,
    out: mpsc::Sender<Vec<u8>>,
}
impl Screen {
    /// `written` runs after each part, on the thread that writes. `lost` runs
    /// if the terminal is gone.
    pub fn new(
        area: Rect,
        written: impl Fn() + Send + 'static,
        lost: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (out, parts) = mpsc::channel::<Vec<u8>>();
        // A slow terminal stops only this thread.
        std::thread::Builder::new()
            .name("writer".into())
            .spawn(move || {
                for bytes in parts {
                    let mut stdout = std::io::stdout().lock();
                    if stdout
                        .write_all(&bytes)
                        .and_then(|()| stdout.flush())
                        .is_err()
                    {
                        return lost();
                    }
                    drop(stdout);
                    written();
                }
            })?;
        Ok(Self::with(area, out))
    }
    fn with(area: Rect, out: mpsc::Sender<Vec<u8>>) -> Self {
        Self {
            shown: Buffer::empty(area),
            wanted: Buffer::empty(area),
            first: vec![],
            urgent: false,
            place: 0,
            rest: false,
            writing: false,
            clear: true,
            link: Link::new(cfg!(not(unix)), Instant::now()),
            out,
        }
    }
    pub fn area(&self) -> Rect {
        self.wanted.area
    }
    pub fn resize(&mut self, area: Rect) {
        self.shown = Buffer::empty(area);
        self.wanted = Buffer::empty(area);
        self.first.clear();
        self.urgent = false;
        self.place = 0;
        self.rest = false;
        self.clear = true;
    }
    pub fn reply(&mut self) {
        self.reply_at(Instant::now());
    }
    fn reply_at(&mut self, now: Instant) {
        self.link.reply(now);
    }
    pub fn written(&mut self) {
        self.writing = false;
    }
    pub fn writing(&self) -> bool {
        self.writing
    }
    /// Replies that did not come yet.
    pub fn waits_for_replies(&self) -> bool {
        !self.link.waiting.is_empty() && !self.link.silent
    }
    /// All of the last picture went out. A new picture of data waits for this:
    /// on a slow link, a plot would show rows from different times.
    pub fn complete(&self) -> bool {
        !self.rest
    }
    /// The next picture of data.
    pub fn picture(&mut self, next: Buffer) {
        self.wanted = next;
        self.rest = true;
    }
    /// The next picture after a key, and the picture before the key. The cells
    /// that the key changed go out first; new data waits.
    pub fn reaction(&mut self, before: &Buffer, next: Buffer) {
        if before.area == next.area {
            let changed = before.content.iter().zip(&next.content).enumerate();
            let changed = changed.filter(|(_, (a, b))| a != b).map(|(i, _)| i);
            // The rest of the last key goes after this key.
            let rest = std::mem::take(&mut self.first);
            self.first = changed.chain(rest).collect();
            self.urgent = !self.first.is_empty();
        }
        self.picture(next);
    }
    /// The time of the next part, if the terminal must get one.
    pub fn next(&self) -> Option<Instant> {
        (self.rest && !self.writing).then(|| self.link.next())
    }
    /// The bytes for a cell after the cell `before`: its text, a new place and
    /// a new style.
    fn cost(&self, i: usize, before: Option<usize>) -> usize {
        let cell = &self.wanted.content[i];
        let style = |c: &Cell| (c.fg, c.bg, c.modifier);
        let place = if before.is_some_and(|b| b + 1 == i) {
            0
        } else {
            7
        };
        let same = before.is_some_and(|b| style(&self.wanted.content[b]) == style(cell));
        cell.symbol().len() + place + if same { 0 } else { 11 }
    }
    /// Sends the next part, if the link is ready for it.
    pub fn send(&mut self) {
        self.send_at(Instant::now());
    }
    fn send_at(&mut self, now: Instant) {
        if !self.rest || self.writing {
            return;
        }
        if !self.link.silent && self.link.shortest == f64::MAX && self.link.waiting.is_empty() {
            // The first reply gives the delay without the time for a picture.
            self.link.sent(REQUEST.len(), now);
            self.link.next = now + FIRST;
            self.writing = self.out.send(REQUEST.to_vec()).is_ok();
            return;
        }
        let ready = self.link.open(now);
        if !ready && !self.urgent {
            return;
        }
        self.urgent = false;
        // One part, with a limit in bytes: one cell needs 1 to 20 bytes.
        let most = self.link.part();
        let (mut cells, mut bytes, mut before) = (vec![], 0, None);
        let mut add = |i: usize| {
            if self.shown.content[i] != self.wanted.content[i] {
                bytes += self.cost(i, before);
                before = Some(i);
                cells.push(i);
            }
            bytes < most
        };
        // The cells of a key go alone, or the reaction would be slow.
        let mut used = 0;
        for i in &self.first {
            used += 1;
            if !add(*i) {
                break;
            }
        }
        if self.first.is_empty() {
            let count = self.wanted.content.len();
            let mut seen = 0;
            for i in (0..count).map(|k| (self.place + k) % count) {
                seen += 1;
                if !add(i) {
                    break;
                }
            }
            self.place = (self.place + seen).checked_rem(count).unwrap_or(0);
        }
        self.first.drain(..used);
        cells.sort_unstable();
        cells.dedup();
        cells.retain(|i| self.shown.content[*i] != self.wanted.content[*i]);
        let mut list: Vec<(u16, u16, Cell)> = Vec::with_capacity(cells.len());
        for i in cells {
            let mut cell = self.wanted.content[i].clone();
            self.shown.content[i] = cell.clone();
            let (x, y) = self.wanted.pos_of(i);
            // The second half of a wide character comes with the first half.
            if x > 0 && crate::text::width(self.wanted.content[i - 1].symbol()) > 1 {
                continue;
            }
            // The last gate: no control character goes out, from any view.
            if cell.symbol().chars().any(unsafe_char) {
                cell.set_symbol("·");
            }
            list.push((x, y, cell));
        }
        self.rest = self.shown.content != self.wanted.content;
        if list.is_empty() && !self.clear {
            return;
        }
        let mut bytes = vec![];
        if std::mem::take(&mut self.clear) {
            let _ = queue!(bytes, terminal::Clear(terminal::ClearType::All));
        }
        let _ = CrosstermBackend::new(&mut bytes).draw(list.iter().map(|(x, y, c)| (*x, *y, c)));
        if !self.link.silent {
            bytes.extend_from_slice(REQUEST);
            self.link.sent(bytes.len(), now);
        }
        self.writing = self.out.send(bytes).is_ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Style;

    fn screen(width: u16, height: u16) -> (Screen, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel();
        (Screen::with(Rect::new(0, 0, width, height), tx), rx)
    }
    fn picture(area: Rect, text: &str) -> Buffer {
        let mut b = Buffer::empty(area);
        b.set_string(0, 0, text, Style::default());
        b
    }

    #[test]
    fn a_large_picture_goes_out_in_parts_and_a_key_comes_first() {
        let (mut s, rx) = screen(200, 60);
        s.link.silent = false;
        s.link.rate = 5000.;
        let mut full = Buffer::empty(s.area());
        for y in 0..60 {
            full.set_string(0, y, "x".repeat(200), Style::default());
        }
        s.picture(full.clone());
        s.send();
        let part = rx.try_recv().unwrap();
        assert!(part.len() < 2000, "{} bytes", part.len());
        assert!(part.ends_with(b"\x1b[5n"));
        s.written();
        // The link is busy now: only the cell of the key goes out.
        let before = full.clone();
        full.set_string(0, 59, "K", Style::default());
        s.send();
        assert!(rx.try_recv().is_err());
        s.reaction(&before, full);
        s.send();
        let part = String::from_utf8(rx.try_recv().unwrap()).unwrap();
        assert!(part.contains('K') && !part.contains('x'), "{part:?}");
    }

    /// A key that changes the full screen must not make a queue for the next key.
    #[test]
    #[cfg_attr(not(unix), ignore = "no paced output")]
    fn a_large_reaction_goes_out_in_parts_with_pauses() {
        let (mut s, rx) = screen(120, 40);
        s.clear = false;
        s.link.rate = 16_000.;
        (s.link.shortest, s.link.replied) = (0.2, true);
        let before = Buffer::empty(s.area());
        let mut next = before.clone();
        for y in 0..40 {
            next.set_string(0, y, "x".repeat(120), Style::default());
        }
        s.link.next = Instant::now() + Duration::from_secs(1);
        s.reaction(&before, next);
        for _ in 0..5 {
            s.send();
            s.written();
        }
        // The first part does not wait. The others wait for the link.
        assert_eq!(rx.try_iter().count(), 1);
        assert!(s.next().unwrap() > Instant::now());
    }

    /// 16 KB/s and 200 ms: the estimate must be correct after two replies.
    #[test]
    fn a_slow_link_is_known_after_two_replies() {
        let mut link = Link::new(false, Instant::now());
        link.shortest = 0.2;
        for bytes in [3000, 400] {
            let time = 0.2 + bytes as f64 / 16_000.;
            let sent = Instant::now() - Duration::from_secs_f64(time);
            link.waiting.push_back((sent, bytes));
            link.reply(Instant::now());
        }
        assert!(
            (12_000. ..20_000.).contains(&link.rate),
            "{} B/s",
            link.rate
        );
    }

    /// The first replies of a real SSH connection: the small request came back
    /// together with the picture, so the delay seemed long.
    #[test]
    fn a_shorter_delay_corrects_the_speed() {
        let now = Instant::now();
        let mut link = Link::new(false, now);
        for (bytes, time) in [(4, 0.485), (4205, 0.527), (84, 0.23)] {
            link.waiting.push_back((now, bytes));
            link.reply(now + Duration::from_secs_f64(time));
        }
        assert!(link.rate < 20_000., "{} B/s", link.rate);
    }

    /// A link with a speed, a delay of 200 ms and replies that are up to 12 ms
    /// late. There is always more to send. Returns the used part of the speed
    /// and the queue that a key would find: 95 % and the longest, in ms.
    fn simulate(speed: f64, from: f64) -> (f64, f64, f64) {
        let start = Instant::now();
        let at = |t: f64| start + Duration::from_secs_f64(t);
        let mut link = Link::new(false, start);
        (link.shortest, link.replied, link.rate) = (0.2, true, from);
        let (mut free, mut bytes, mut queues) = (0f64, 0, vec![]);
        let mut replies: VecDeque<f64> = VecDeque::new();
        let mut random = 1u32;
        for step in 0..60_000 {
            let t = step as f64 / 1000.;
            while replies.front().is_some_and(|r| *r <= t) {
                replies.pop_front();
                link.reply(at(t));
            }
            if link.open(at(t)) {
                let part = link.part();
                link.sent(part, at(t));
                random = random.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let late = f64::from(random >> 16 & 0xff) / 255. * 0.012;
                free = free.max(t + 0.1) + (part + OVERHEAD) as f64 / speed;
                let last = replies.back().copied().unwrap_or(0.);
                replies.push_back((free + 0.1 + late).max(last));
                if t > 10. {
                    bytes += part + OVERHEAD;
                }
            }
            if t > 10. {
                queues.push((free - t - 0.1).max(0.) * 1000.);
            }
        }
        queues.sort_unstable_by(f64::total_cmp);
        let used = bytes as f64 / 50. / speed;
        (
            used,
            queues[queues.len() * 95 / 100],
            queues[queues.len() - 1],
        )
    }
    #[test]
    fn a_link_is_used_well_and_has_no_long_queue() {
        let mut failed = vec![];
        for speed in [4_000., 16_000., 100_000.] {
            for from in [speed / 10., speed, speed * 3.] {
                let (used, most, longest) = simulate(speed, from);
                let text =
                    format!("{speed} B/s from {from}: {used:.2}, {most:.0}, {longest:.0} ms");

                // The smallest part needs 60 ms at 4 KB/s.
                let limit = if speed < 10_000. { 130. } else { 60. };
                if !(used > 0.8 && most < limit) {
                    failed.push(text);
                }
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }
    /// The real use of a link with a delay of 200 ms: small changes of the data
    /// 5 times each second, and a key each second. `cells` is the size of the
    /// change of the key. Returns the reactions to the keys in ms.
    fn keys(speed: f64, cells: usize, data: usize) -> Vec<f64> {
        let (mut s, rx) = screen(120, 40);
        let start = Instant::now();
        let at = |t: f64| start + Duration::from_secs_f64(t);
        let mut random = 7u32;
        let mut any = move |n: usize| {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (random >> 8) as usize % n
        };
        let mut wanted = Buffer::empty(s.area());
        let count = wanted.content.len();
        let (mut free, mut replies) = (0f64, VecDeque::<f64>::new());
        let (mut out, mut waits) = (vec![], None);
        let (mut key_at, mut fresh, mut key) = (3., false, 0);
        for step in 0..300_000 {
            let t = step as f64 / 1000.;
            while replies.front().is_some_and(|r| *r <= t) {
                replies.pop_front();
                s.reply_at(at(t));
            }
            if step % 200 == 0 {
                for _ in 0..data {
                    let letter = ["1", "2", "3", "4"][any(4)];
                    wanted.content[120 + any(count - 120)].set_symbol(letter);
                }
                fresh = true;
            }
            if t >= key_at {
                let before = wanted.clone();
                key += 1;
                let mark = ["A", "B", "C"][key % 3];
                wanted.content[0].set_symbol(mark);
                let first = 120 + any(count - 119 - cells);
                for cell in &mut wanted.content[first..first + cells] {
                    cell.set_symbol(["x", "y", "z", " "][any(4)]);
                }
                s.reaction(&before, wanted.clone());
                waits = Some((t - 0.1, mark));
                key_at = t + 0.7 + any(800) as f64 / 1000.;
                fresh = false;
            } else if fresh && s.complete() {
                s.picture(wanted.clone());
                fresh = false;
            }
            s.send_at(at(t));
            s.written();
            for part in rx.try_iter() {
                free = free.max(t + 0.1) + (part.len() + OVERHEAD) as f64 / speed;
                let late = any(12) as f64 / 1000.;
                let last = replies.back().copied().unwrap_or(0.);
                for _ in 0..part.windows(4).filter(|w| *w == REQUEST).count() {
                    replies.push_back((free + 0.1 + late).max(last));
                }
                if let Some((from, mark)) = waits {
                    if s.shown.content[0].symbol() == mark {
                        out.push((free - from) * 1000.);
                        waits = None;
                    }
                }
            }
        }
        out.sort_unstable_by(f64::total_cmp);
        out
    }
    /// R19: a key shows its reaction in 300 ms.
    #[test]
    #[cfg_attr(not(unix), ignore = "no paced output")]
    fn a_key_has_a_fast_reaction_after_large_changes() {
        let mut failed = vec![];
        for (cells, data) in [(30, 40), (1500, 300), (4000, 100), (4000, 300)] {
            let times = keys(16_000., cells, data);
            let part = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
            let slow = times.iter().filter(|t| **t > 300.).count();
            if slow > 0 {
                failed.push((cells, data, slow, part(0.5), part(0.95), part(1.)));
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    /// The first picture is large, so its reply does not give the delay.
    #[test]
    #[cfg_attr(not(unix), ignore = "no paced output")]
    fn the_first_picture_comes_after_a_small_request() {
        let (mut s, rx) = screen(80, 24);
        s.picture(picture(s.area(), &"x".repeat(80)));
        for _ in 0..3 {
            s.send();
            s.written();
        }
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [REQUEST]);
        s.reply();
        s.send();
        assert!(rx.try_recv().unwrap().ends_with(REQUEST));
    }

    /// One cell needs 1 byte, or more than 20 with a place and a colour.
    #[test]
    #[cfg_attr(not(unix), ignore = "no paced output")]
    fn a_part_has_a_limit_in_bytes() {
        use ratatui::style::Color;
        let (mut s, rx) = screen(100, 40);
        s.link.shortest = 0.001;
        s.clear = false;
        s.link.rate = 16_000.;
        let mut next = Buffer::empty(s.area());
        for i in (0..next.content.len()).step_by(3) {
            let colour = if i % 2 == 0 { Color::Red } else { Color::Cyan };
            next.content[i].set_symbol("⣿").set_fg(colour);
        }
        for key in [false, true] {
            s.shown = Buffer::empty(s.area());
            s.link.next = Instant::now();
            if key {
                s.reaction(&Buffer::empty(s.area()), next.clone());
            } else {
                s.picture(next.clone());
            }
            s.send();
            s.written();
            let bytes = rx.recv().unwrap().len();
            assert!(
                (300..=800).contains(&bytes),
                "{bytes} bytes, and 640 are 40 ms"
            );
            s.wanted = Buffer::empty(s.area());
            s.first.clear();
        }
    }

    #[test]
    fn a_terminal_that_never_replies_gets_all_pictures() {
        let (mut s, rx) = screen(80, 24);
        let old = Instant::now() - LATE - Duration::from_millis(10);
        s.link.silent = false;
        s.link.waiting = VecDeque::from([(old, 10); PARTS]);
        s.picture(picture(s.area(), "text"));
        s.send();
        assert!(s.link.silent);
        assert!(!rx.try_recv().unwrap().ends_with(b"\x1b[5n"));
        assert!(!s.waits_for_replies());
    }

    #[test]
    fn no_control_character_goes_out() {
        let (mut s, rx) = screen(80, 24);
        s.link.shortest = 0.001;
        let mut b = picture(s.area(), "ab");
        b.content[0].set_symbol("\x1b");
        b.content[1].set_symbol("\u{202e}");
        s.picture(b);
        s.send();
        let bytes = String::from_utf8(rx.try_recv().unwrap()).unwrap();
        assert!(bytes.contains("··"), "{bytes:?}");
        // Each ESC starts a sequence of this program.
        for part in bytes.split('\x1b').skip(1) {
            assert!(part.starts_with('['), "{bytes:?}");
        }
        assert!(!bytes.contains('\u{202e}'));
    }

    #[test]
    fn an_equal_picture_sends_nothing() {
        let (mut s, rx) = screen(80, 24);
        s.link.shortest = 0.001;
        s.picture(picture(s.area(), "速度"));
        s.send();
        let bytes = String::from_utf8(rx.try_recv().unwrap()).unwrap();
        assert!(bytes.contains('速') && bytes.contains('度'), "{bytes:?}");
        s.written();
        s.link = Link::new(false, Instant::now());
        s.link.shortest = 0.001;
        s.reaction(&Buffer::empty(s.area()), picture(s.area(), "速度"));
        s.send();
        assert!(rx.try_recv().is_err());
        assert!(s.next().is_none());
    }
}
