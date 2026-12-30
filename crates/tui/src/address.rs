//! The box of the Connect view that takes an address and a port.
use crate::text::Field;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::net::{IpAddr, SocketAddr};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Host,
    Port,
    Transport,
}

#[derive(Debug, Clone, Default)]
pub struct AddressBox {
    pub host: Field,
    /// Empty: the port of the device or of the protocol.
    pub port: Field,
    /// The part that gets the keys.
    pub focus: Option<Part>,
    /// The part is new: the next text replaces its old text.
    pub replace: bool,
    pub error: Option<String>,
    /// The text did not change after the connection started.
    pub sent: bool,
}

/// What a key asks for.
#[derive(Debug, PartialEq)]
pub enum Ask {
    Nothing,
    Connect,
    Transport,
}

impl AddressBox {
    pub fn go(&mut self, focus: Option<Part>) {
        self.focus = focus;
        self.replace = focus.is_some();
        if focus.is_none() {
            self.error = None;
        }
    }
    pub fn set(&mut self, host: &str, port: Option<u16>) {
        self.host = Field::new(host);
        self.port = Field::new(&port.map_or_else(String::new, |p| p.to_string()));
        self.replace = true;
        self.error = None;
    }
    fn field(&mut self) -> Option<&mut Field> {
        match self.focus? {
            Part::Host => Some(&mut self.host),
            Part::Port => Some(&mut self.port),
            Part::Transport => None,
        }
    }
    fn next(&mut self) {
        self.split();
        self.go(Some(match self.focus {
            Some(Part::Host) => Part::Port,
            Some(Part::Port) => Part::Transport,
            _ => Part::Host,
        }));
    }
    fn back(&mut self) {
        self.split();
        self.go(Some(match self.focus {
            Some(Part::Transport) => Part::Port,
            Some(Part::Port) => Part::Host,
            _ => Part::Transport,
        }));
    }
    pub fn key(&mut self, key: KeyEvent) -> Ask {
        self.sent = false;
        let at_start = self.field().is_none_or(|f| f.at_start());
        let at_end = self.field().is_none_or(|f| f.at_end());
        match key.code {
            KeyCode::Enter => {
                self.split();
                return Ask::Connect;
            }
            KeyCode::Tab => self.next(),
            KeyCode::BackTab => self.back(),
            KeyCode::Esc | KeyCode::Down => self.go(None),
            KeyCode::Right if at_end && self.focus != Some(Part::Transport) => self.next(),
            KeyCode::Left if at_start && self.focus != Some(Part::Host) => self.back(),
            KeyCode::Char(' ' | 't' | 'T') if self.focus == Some(Part::Transport) => {
                self.error = None;
                return Ask::Transport;
            }
            code => {
                self.error = None;
                let command = KeyModifiers::CONTROL | KeyModifiers::ALT;
                let text = matches!(code, KeyCode::Char(_)) && !key.modifiers.intersects(command);
                let clear = text || matches!(code, KeyCode::Backspace | KeyCode::Delete);
                let replace = std::mem::take(&mut self.replace) && clear;
                if let Some(field) = self.field() {
                    if replace {
                        field.clear();
                    }
                    field.key(key);
                }
            }
        }
        Ask::Nothing
    }
    pub fn paste(&mut self, text: &str) {
        self.sent = false;
        self.error = None;
        let replace = std::mem::take(&mut self.replace);
        if let Some(field) = self.field() {
            if replace {
                field.clear();
            }
            field.paste(text.trim());
        }
        self.split();
    }
    /// Moves a port from the address field to its own field.
    fn split(&mut self) {
        let text = self.host.text().trim().to_string();
        let (host, port) = match text.parse::<SocketAddr>() {
            Ok(a) => (a.ip().to_string(), a.port().to_string()),
            Err(_) => match text.rsplit_once(':') {
                Some((host, port)) if !host.contains(':') => (host.into(), port.trim().into()),
                _ => return,
            },
        };
        self.host = Field::new(host.trim());
        if !port.is_empty() {
            self.port = Field::new(&port);
        }
    }
    /// The address to connect to, or the reason why it is not possible.
    pub fn address(&self) -> Result<String, String> {
        let host = self.host.text().trim();
        if host.is_empty() {
            return Err("Enter an IP address".into());
        }
        let ip = host.parse::<IpAddr>().ok();
        // A name has a letter; without one, this is an incorrect number.
        let name = host.chars().any(|c| c.is_ascii_alphabetic())
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c));
        if ip.is_none() && !name {
            return Err("The address is not correct, for example 192.168.1.20".into());
        }
        let port = self.port.text().trim();
        if port.is_empty() {
            return Ok(host.into());
        }
        let port = port.parse::<u16>().ok().filter(|p| *p != 0);
        let port = port.ok_or("The port must be a number from 1 to 65535")?;
        Ok(match ip {
            Some(ip) => SocketAddr::new(ip, port).to_string(),
            None => format!("{host}:{port}"),
        })
    }
}
