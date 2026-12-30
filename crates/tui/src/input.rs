//! Keys, pasted text and the replies of the terminal.
//!
//! On Linux and macOS this module reads the bytes itself, because the paced
//! output needs the reply to a status request, and crossterm drops it.
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Key(KeyEvent),
    Paste(String),
    /// The reply to a status request.
    Reply,
}

const REPLY: &[u8] = b"\x1b[0n";
const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";
/// The longest paste that a text field can need.
const LONGEST_PASTE: usize = 4096;

/// Makes keys from the bytes of the terminal.
#[derive(Default)]
pub struct Parser {
    bytes: Vec<u8>,
    /// The pasted text, while a paste is not complete.
    paste: Option<Vec<u8>>,
}
impl Parser {
    /// Whether more bytes can change the meaning of the last ones.
    pub fn waits(&self) -> bool {
        !self.bytes.is_empty()
    }
    /// No more bytes came: a single ESC is the Esc key, and an incomplete
    /// sequence is not a key.
    pub fn timeout(&mut self) -> Option<Input> {
        let escape = self.bytes == b"\x1b" && self.paste.is_none();
        if self.paste.is_none() {
            self.bytes.clear();
        }
        escape.then(|| key(KeyCode::Esc))
    }
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Input> {
        self.bytes.extend_from_slice(bytes);
        let mut out = vec![];
        while !self.bytes.is_empty() {
            if self.paste.is_some() {
                if !self.pasted(&mut out) {
                    break;
                }
                continue;
            }
            match parse(&self.bytes) {
                Step::More => break,
                Step::Skip(n) => drop(self.bytes.drain(..n)),
                Step::Paste => {
                    self.bytes.drain(..PASTE_START.len());
                    self.paste = Some(vec![]);
                }
                Step::Input(n, input) => {
                    self.bytes.drain(..n);
                    out.push(input);
                }
            }
        }
        unmarked_paste(out)
    }
    /// Takes the bytes of a paste; false if its end is not here.
    fn pasted(&mut self, out: &mut Vec<Input>) -> bool {
        let Some(text) = &mut self.paste else {
            return true;
        };
        let end = find(&self.bytes, PASTE_END);
        // Without an end, the last bytes can be the start of the end mark.
        let take = end.unwrap_or(self.bytes.len().saturating_sub(PASTE_END.len() - 1));
        let room = LONGEST_PASTE.saturating_sub(text.len());
        text.extend(self.bytes.drain(..take).take(room));
        if end.is_none() {
            return false;
        }
        self.bytes.drain(..PASTE_END.len());
        let text = self.paste.take().unwrap_or_default();
        out.push(Input::Paste(String::from_utf8_lossy(&text).into_owned()));
        true
    }
}

/// Some terminals, for example the Linux console, do not mark pasted text.
/// A person cannot type text and Enter in one read, so this is a paste, and
/// its Enter must not operate anything.
fn unmarked_paste(inputs: Vec<Input>) -> Vec<Input> {
    let is = |wanted: fn(&KeyCode) -> bool| {
        inputs
            .iter()
            .any(|i| matches!(i, Input::Key(k) if wanted(&k.code)))
    };
    if !(is(|c| matches!(c, KeyCode::Char(_))) && is(|c| *c == KeyCode::Enter)) {
        return inputs;
    }
    let mut text = String::new();
    let mut out = vec![];
    for input in inputs {
        match input {
            Input::Key(KeyEvent {
                code: KeyCode::Char(c),
                ..
            }) => text.push(c),
            Input::Key(_) => {}
            other => out.push(other),
        }
    }
    out.push(Input::Paste(text));
    out
}

/// A line end that comes this soon after text is a part of a paste. A person
/// needs more time to press the next key.
const PASTE_GAP: Duration = Duration::from_millis(20);

/// Finds an unmarked paste that comes in more than one read.
#[derive(Default)]
pub struct Pace {
    /// When the last text came.
    text: Option<Instant>,
}
impl Pace {
    /// Removes an Enter that comes too soon after text.
    pub fn check(&mut self, mut inputs: Vec<Input>, now: Instant) -> Vec<Input> {
        let soon = |t: Instant| now.saturating_duration_since(t) < PASTE_GAP;
        let enter = |i: &Input| matches!(i, Input::Key(k) if k.code == KeyCode::Enter);
        let count = inputs.len();
        if self.text.is_some_and(soon) {
            inputs.retain(|i| !enter(i));
        }
        let text = |i: &Input| match i {
            Input::Key(k) => matches!(k.code, KeyCode::Char(_)),
            Input::Paste(_) => true,
            Input::Reply => false,
        };
        // After a removed line end, more lines can come.
        if inputs.len() < count || inputs.iter().any(text) {
            self.text = Some(now);
        }
        inputs
    }
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes.windows(wanted.len()).position(|w| w == wanted)
}
fn key(code: KeyCode) -> Input {
    Input::Key(KeyEvent::new(code, KeyModifiers::NONE))
}

enum Step {
    More,
    Skip(usize),
    Paste,
    Input(usize, Input),
}

fn parse(bytes: &[u8]) -> Step {
    match bytes[0] {
        0x1b => escape(bytes),
        b'\r' | b'\n' => Step::Input(1, key(KeyCode::Enter)),
        b'\t' => Step::Input(1, key(KeyCode::Tab)),
        0x7f | 0x08 => Step::Input(1, key(KeyCode::Backspace)),
        0 => Step::Skip(1),
        c @ 1..=26 => {
            let letter = (c - 1 + b'a') as char;
            let event = KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL);
            Step::Input(1, Input::Key(event))
        }
        0x1c..=0x1f => Step::Skip(1),
        first => {
            let length = match first {
                0..=0x7f => 1,
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return Step::Skip(1),
            };
            match std::str::from_utf8(&bytes[..length.min(bytes.len())]) {
                Ok(text) => match text.chars().next() {
                    Some(c) => Step::Input(length, key(KeyCode::Char(c))),
                    None => Step::Skip(1),
                },
                // The rest of the character is not here.
                Err(e) if bytes.len() < length && e.error_len().is_none() => Step::More,
                Err(_) => Step::Skip(1),
            }
        }
    }
}

fn escape(bytes: &[u8]) -> Step {
    match bytes.get(1) {
        None => Step::More,
        // Esc, then another sequence.
        Some(0x1b) => Step::Input(1, key(KeyCode::Esc)),
        Some(b'O') => match bytes.get(2) {
            None => Step::More,
            Some(c) => letter(*c).map_or(Step::Skip(3), |code| Step::Input(3, key(code))),
        },
        // The function keys of the Linux console: ESC [ [ A.
        Some(b'[') if bytes.get(2) == Some(&b'[') => match bytes.get(3) {
            None => Step::More,
            Some(c @ b'A'..=b'E') => Step::Input(4, key(KeyCode::F(c - b'A' + 1))),
            Some(_) => Step::Skip(4),
        },
        Some(b'[') => {
            // The parameters end with a character from `@` to `~`.
            let Some(end) = bytes[2..].iter().position(|c| !(0x20..=0x3f).contains(c)) else {
                // This is not a sequence of a keyboard.
                return if bytes.len() > 64 {
                    Step::Skip(bytes.len())
                } else {
                    Step::More
                };
            };
            let end = end + 2;
            let sequence = &bytes[..=end];
            if sequence == REPLY {
                return Step::Input(sequence.len(), Input::Reply);
            }
            if sequence == PASTE_START {
                return Step::Paste;
            }
            // A changed key, for example Shift+Up, is not the key.
            let code = match (&sequence[2..end], bytes[end]) {
                (b"", c) => letter(c),
                (number, b'~') => match number {
                    b"1" | b"7" => Some(KeyCode::Home),
                    b"3" => Some(KeyCode::Delete),
                    b"4" | b"8" => Some(KeyCode::End),
                    b"5" => Some(KeyCode::PageUp),
                    b"6" => Some(KeyCode::PageDown),
                    b"11" => Some(KeyCode::F(1)),
                    _ => None,
                },
                _ => None,
            };
            match code {
                Some(code) => Step::Input(sequence.len(), key(code)),
                None => Step::Skip(sequence.len()),
            }
        }
        // Alt and a key: not used, and it must not operate as the key.
        Some(_) => Step::Skip(2),
    }
}
fn letter(c: u8) -> Option<KeyCode> {
    Some(match c {
        b'A' => KeyCode::Up,
        b'B' => KeyCode::Down,
        b'C' => KeyCode::Right,
        b'D' => KeyCode::Left,
        b'H' => KeyCode::Home,
        b'F' => KeyCode::End,
        b'Z' => KeyCode::BackTab,
        b'P' => KeyCode::F(1),
        b'M' => KeyCode::Enter,
        _ => return None,
    })
}

/// Reads the terminal until `send` returns false or the terminal is gone.
/// Then it calls `end`.
#[cfg(unix)]
pub fn read(mut send: impl FnMut(Input) -> bool, end: impl FnOnce()) {
    let mut parser = Parser::default();
    let mut pace = Pace::default();
    let mut buffer = [0u8; 1024];
    loop {
        let mut wait = libc::pollfd {
            fd: 0,
            events: libc::POLLIN,
            revents: 0,
        };
        let time = if parser.waits() { 50 } else { -1 };
        // SAFETY: `wait` is one valid pollfd for the time of the call.
        let ready = unsafe { libc::poll(&mut wait, 1, time) };
        if ready == 0 {
            if parser.timeout().is_some_and(|input| !send(input)) {
                return;
            }
            continue;
        }
        // SAFETY: the buffer is valid for its full length.
        let n = unsafe { libc::read(0, buffer.as_mut_ptr().cast(), buffer.len()) };
        if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        if n <= 0 {
            return end();
        }
        let inputs = parser.feed(&buffer[..n as usize]);
        for input in pace.check(inputs, Instant::now()) {
            if !send(input) {
                return;
            }
        }
    }
}

/// Reads the console of Windows with crossterm. There is no status reply.
#[cfg(not(unix))]
pub fn read(mut send: impl FnMut(Input) -> bool, end: impl FnOnce()) {
    use ratatui::crossterm::event::{self, Event, KeyEventKind};
    let mut pace = Pace::default();
    loop {
        let Ok(first) = event::read() else {
            return end();
        };
        let mut inputs = vec![];
        let mut next = Some(first);
        // Text that is already here came at one time: possibly a paste.
        while let Some(event) = next.take() {
            match event {
                Event::Key(k) if k.kind != KeyEventKind::Release => inputs.push(Input::Key(k)),
                Event::Paste(text) => inputs.push(Input::Paste(text)),
                _ => {}
            }
            if event::poll(Duration::ZERO).unwrap_or(false) {
                next = event::read().ok();
            }
        }
        for input in pace.check(unmarked_paste(inputs), Instant::now()) {
            if !send(input) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn all(parts: &[&[u8]]) -> Vec<Input> {
        let mut parser = Parser::default();
        parts.iter().flat_map(|p| parser.feed(p)).collect()
    }

    #[test]
    fn keys_of_terminals_are_known() {
        for (bytes, code) in [
            (&b"\x1b[A"[..], KeyCode::Up),
            (b"\x1bOB", KeyCode::Down),
            (b"\x1b[5~", KeyCode::PageUp),
            (b"\x1b[6~", KeyCode::PageDown),
            (b"\x1b[1~", KeyCode::Home),
            (b"\x1bOP", KeyCode::F(1)),
            (b"\x1b[[A", KeyCode::F(1)),
            (b"\x1b[11~", KeyCode::F(1)),
            (b"\x1b[Z", KeyCode::BackTab),
            (b"\r", KeyCode::Enter),
            (b"\x7f", KeyCode::Backspace),
            ("µ".as_bytes(), KeyCode::Char('µ')),
        ] {
            assert_eq!(all(&[bytes]), [key(code)], "{bytes:?}");
            // The same bytes, one at a time.
            let single: Vec<&[u8]> = bytes.chunks(1).collect();
            assert_eq!(all(&single), [key(code)], "{bytes:?}");
        }
        assert_eq!(
            all(&[b"\x03"]),
            [Input::Key(KeyEvent::new(
                KeyCode::Char('c'),
                KeyModifiers::CONTROL
            ))]
        );
    }

    #[test]
    fn an_unknown_sequence_operates_no_key() {
        for bytes in [
            &b"\x1b[1;5A"[..],
            b"\x1b[?62;c",
            b"\x1b[<0;10;10M",
            b"\x1bq",
            b"\x1b[24~",
            b"\xff\xfe",
            b"\x1bOx",
        ] {
            assert_eq!(all(&[bytes]), [], "{bytes:?}");
        }
    }

    #[test]
    fn esc_needs_a_moment_and_a_reply_is_not_a_key() {
        let mut parser = Parser::default();
        assert_eq!(parser.feed(b"\x1b"), []);
        assert!(parser.waits());
        assert_eq!(parser.timeout(), Some(key(KeyCode::Esc)));
        assert!(!parser.waits());
        assert_eq!(parser.feed(b"\x1b["), []);
        assert_eq!(parser.timeout(), None);
        assert_eq!(
            all(&[b"\x1b[0", b"nq"]),
            [Input::Reply, key(KeyCode::Char('q'))]
        );
    }

    #[test]
    fn pasted_text_is_never_a_key() {
        let text = "q\r1\x1b[AC\r";
        let bytes = format!("\x1b[200~{text}\x1b[201~x");
        let wanted = [Input::Paste(text.into()), key(KeyCode::Char('x'))];
        assert_eq!(all(&[bytes.as_bytes()]), wanted);
        let single: Vec<&[u8]> = bytes.as_bytes().chunks(1).collect();
        assert_eq!(all(&single), wanted);
        // A pause in a paste does not end it.
        let mut parser = Parser::default();
        parser.feed(b"\x1b[200~q\x1b");
        assert_eq!(parser.timeout(), None);
        assert_eq!(parser.feed(b"[201~"), [Input::Paste("q".into())]);
        // A terminal that does not mark the paste.
        assert_eq!(all(&[b"\r500\r"]), [Input::Paste("500".into())]);
    }

    #[test]
    fn a_line_end_soon_after_text_is_a_part_of_a_paste() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let text = |c| vec![key(KeyCode::Char(c))];
        let enter = || vec![key(KeyCode::Enter)];
        let mut pace = Pace::default();
        assert_eq!(pace.check(enter(), at(0)), enter());
        assert_eq!(pace.check(text('5'), at(1)), text('5'));
        assert_eq!(pace.check(enter(), at(3)), []);
        // The next lines of the same paste.
        assert_eq!(pace.check(enter(), at(15)), []);
        assert_eq!(pace.check(text('6'), at(16)), text('6'));
        // A person presses Enter later.
        assert_eq!(pace.check(enter(), at(40)), enter());
        assert_eq!(pace.check(enter(), at(41)), enter());
    }
}
