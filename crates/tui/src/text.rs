//! Text for the screen: no control sequences, a known width, and text fields.
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Shown in place of a character that could operate the terminal.
const REPLACEMENT: char = '\u{b7}';

/// A character that can operate the terminal, or that can change the
/// sequence of the characters after it.
pub fn unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// Text from a device or a file, safe for the terminal and on one line.
pub fn clean(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            // The thin space of `model::grouped`: some terminals show it wide.
            '\u{2009}' => ' ',
            c if unsafe_char(c) => REPLACEMENT,
            c => c,
        })
        .collect()
}

/// The same meaning in a character that each terminal font has. The signs for
/// "confirmed", "refused", "sending" and "not known" stay different.
pub fn plain(sign: &str) -> Option<&'static str> {
    Some(match sign {
        "─" | "━" | "—" | "–" | "−" | "▁" | "└" => "-",
        "│" | "║" | "▏" => "|",
        "╭" | "╮" | "╰" | "╯" | "╔" | "╗" | "╚" | "╝" | "✔" => "+",
        "┊" | "╎" | "▒" => ":",
        "═" | "‖" | "▆" => "=",
        "✖" | "×" => "x",
        "●" => "*",
        "○" => "o",
        "◇" => "-",
        "◆" | "█" => "#",
        "⟳" | "↻" => "~",
        "…" | "░" => ".",
        "↑" | "▲" => "^",
        "↓" | "▼" => "v",
        "←" | "‹" => "<",
        "→" | "›" | "▸" => ">",
        "↖" | "↘" => "\\",
        "↗" | "↙" => "/",
        _ => return None,
    })
}

pub fn width(text: &str) -> usize {
    text.width()
}

/// The text in at most `columns` columns; `…` shows that a part is missing.
pub fn cut(text: &str, columns: usize) -> String {
    if width(text) <= columns {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 1;
    for c in text.chars() {
        used += c.width().unwrap_or(0);
        if used > columns {
            break;
        }
        out.push(c);
    }
    if columns > 0 {
        out.push('…');
    }
    out
}
pub fn left(text: &str, columns: usize) -> String {
    let text = cut(text, columns);
    let space = columns - width(&text).min(columns);
    text + &" ".repeat(space)
}
pub fn right(text: &str, columns: usize) -> String {
    let text = cut(text, columns);
    " ".repeat(columns - width(&text).min(columns)) + &text
}
/// The words of the text in lines of at most `columns` columns.
pub fn wrap(text: &str, columns: usize) -> Vec<String> {
    let columns = columns.max(1);
    let mut lines = vec![];
    let mut line = String::new();
    for word in text.split(' ') {
        let mut word = word.to_string();
        if !line.is_empty() && width(&line) + 1 + width(&word) > columns {
            lines.push(std::mem::take(&mut line));
        }
        // A word that is longer than a line continues on the next line.
        while width(&word) > columns {
            let mut used = 0;
            let mut end = word.len();
            for (i, c) in word.char_indices() {
                used += c.width().unwrap_or(0);
                if used > columns {
                    end = i;
                    break;
                }
            }
            if end == 0 {
                // One character is wider than the line.
                return lines;
            }
            let rest = word.split_off(end);
            lines.push(std::mem::replace(&mut word, rest));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&word);
    }
    lines.push(line);
    lines
}

/// A text field of one line.
#[derive(Debug, Clone, Default)]
pub struct Field {
    text: String,
    /// The position in characters.
    cursor: usize,
}
impl Field {
    const LONGEST: usize = 200;
    pub fn new(text: &str) -> Self {
        let mut field = Self::default();
        field.paste(text);
        field
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    fn at(&self, character: usize) -> usize {
        self.text
            .char_indices()
            .nth(character)
            .map_or(self.text.len(), |(i, _)| i)
    }
    fn insert(&mut self, c: char) {
        if self.text.chars().count() < Self::LONGEST {
            self.text.insert(self.at(self.cursor), c);
            self.cursor += 1;
        }
    }
    /// Pasted text: the ends of lines and control characters do not go in.
    pub fn paste(&mut self, text: &str) {
        for c in text.chars().filter(|c| !unsafe_char(*c)) {
            self.insert(c);
        }
    }
    /// Returns whether the key belongs to a text field.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        let length = self.text.chars().count();
        match key.code {
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                if !unsafe_char(c) {
                    self.insert(c);
                }
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.clear(),
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.at(self.cursor));
            }
            KeyCode::Backspace => {}
            KeyCode::Delete => {
                if self.cursor < length {
                    self.text.remove(self.at(self.cursor));
                }
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(length),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = length,
            _ => return false,
        }
        true
    }
    pub fn at_start(&self) -> bool {
        self.cursor == 0
    }
    pub fn at_end(&self) -> bool {
        self.cursor >= self.text.chars().count()
    }
    /// The text before and after the cursor, the last part that fits.
    pub fn parts(&self, columns: usize) -> (String, String) {
        let at = self.at(self.cursor);
        let (before, after) = self.text.split_at(at);
        let mut start = 0;
        while width(&before[start..]) + 1 > columns.max(1) {
            start += before[start..].chars().next().map_or(1, char::len_utf8);
        }
        let before = before[start..].to_string();
        let mut rest = String::new();
        for c in after.chars() {
            if width(&before) + 1 + width(&rest) + c.width().unwrap_or(0) > columns {
                break;
            }
            rest.push(c);
        }
        (before, rest)
    }
}

/// The time of day on this computer.
pub fn time_of_day(ms: f64) -> String {
    // The approved screens must be the same in each run.
    if cfg!(test) {
        return "hh:mm:ss".into();
    }
    zoned(ms).map_or_else(String::new, |t| t.strftime("%H:%M:%S").to_string())
}
fn zoned(ms: f64) -> Option<jiff::ZonedDateTime> {
    static ZONE: std::sync::OnceLock<jiff::tz::TimeZone> = std::sync::OnceLock::new();
    let zone = ZONE.get_or_init(jiff::tz::TimeZone::system).clone();
    let time = jiff::Timestamp::from_millisecond(ms as i64).ok()?;
    Some(time.to_zoned_datetime(zone))
}
/// "today 14:02" or "22 Dec".
pub fn day(ms: f64, now: f64) -> String {
    match (zoned(ms), zoned(now)) {
        (Some(t), Some(n)) if t.date() == n.date() => t.strftime("today %H:%M").to_string(),
        (Some(t), _) => t.strftime("%-d %b").to_string(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_sequence_does_not_stay_in_the_text() {
        let hostile = "A\x1b[2J\x1b]0;title\x07B\u{9b}31m\u{202e}C\u{200b}\r\nD\x7f";
        let text = clean(hostile);
        assert!(!text.chars().any(unsafe_char), "{text:?}");
        assert!(text.starts_with("A·[2J") && text.contains('D'));
        assert_eq!(clean("Drehzahl µ ² 速度"), "Drehzahl µ ² 速度");
    }

    #[test]
    fn text_has_the_wanted_width() {
        for (text, columns) in [
            ("SPINDLE", 4),
            ("速度速度", 4),
            ("速度速度", 5),
            ("a", 0),
            ("", 3),
        ] {
            assert_eq!(width(&left(text, columns)), columns, "{text} {columns}");
            assert_eq!(width(&right(text, columns)), columns, "{text} {columns}");
        }
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
    }

    #[test]
    fn a_field_takes_pasted_text_without_the_ends_of_lines() {
        let mut field = Field::default();
        field.paste("75\n00\r\x1b[A");
        assert_eq!(field.text(), "7500[A");
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        field.key(key(KeyCode::Backspace));
        field.key(key(KeyCode::Left));
        field.key(key(KeyCode::Delete));
        field.key(key(KeyCode::Home));
        field.key(key(KeyCode::Char('-')));
        assert_eq!(field.text(), "-7500");
        assert!(!field.key(key(KeyCode::Enter)));
        assert_eq!(field.parts(3), ("-".into(), "7".into()));
    }
}
