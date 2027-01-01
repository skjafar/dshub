//! The dialogs. Each write and each command goes through one of them, but not
//! a dashboard button that sends at once in DSHub also.
use crate::{stream::Start, text::Field};
use dshub_core::{
    model::{Binding, DisplayFormat, SysCommand, Widget},
    scanner::Network,
};

#[derive(Debug, Clone)]
pub enum Dialog {
    Help {
        top: usize,
    },
    /// Quit while a recording runs.
    Quit,
    /// Takes or releases Control. `owner` had Control when the dialog opened;
    /// `own`: this session has it, so only a release is possible.
    Control {
        owner: i32,
        own: bool,
        release: bool,
    },
    Profiles {
        selected: usize,
    },
    /// The default ports: TCP, UDP, stream. An empty field gives the port of
    /// the library.
    Ports {
        fields: [Field; 3],
        selected: usize,
        error: Option<String>,
    },
    /// A scan of each address of one network.
    Scan {
        networks: Vec<Network>,
        selected: usize,
    },
    /// The range of the Y axis of the plot.
    Range {
        low: Field,
        high: Field,
        /// The second field has the keys.
        second: bool,
        error: Option<String>,
    },
    /// The traces of the plot.
    Traces {
        selected: usize,
    },
    /// The settings of a new stream.
    Stream(Box<Start>),
    /// The channels of the stream that show.
    Channels {
        selected: usize,
    },
    /// The file of a new recording of the stream.
    RecordStream {
        csv: bool,
    },
    Write {
        /// The entry when the dialog opened.
        binding: Binding,
        field: Field,
        format: DisplayFormat,
        error: Option<String>,
    },
    /// The value of a dashboard button, which the user cannot change.
    Set {
        binding: Binding,
        text: String,
        format: DisplayFormat,
        /// The Send button has the keys. At first, Cancel has them.
        send: bool,
        error: Option<String>,
    },
    /// The options of a dashboard list.
    Options {
        widget: Box<Widget>,
        binding: Binding,
        /// At first the present option, so a held Enter key changes nothing.
        selected: Option<usize>,
        error: Option<String>,
    },
    Command {
        command: SysCommand,
        value: Field,
        /// The typed name of the device, for a critical command.
        name: Field,
        focus: Focus,
        error: Option<String>,
    },
}
impl PartialEq for Dialog {
    fn eq(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}
impl Dialog {
    pub fn command(command: SysCommand) -> Self {
        // A held Enter key must not send: Cancel comes first, or the name.
        let focus = if command.critical {
            Focus::Name
        } else {
            Focus::Cancel
        };
        Self::Command {
            command,
            value: Field::new("0"),
            name: Field::default(),
            focus,
            error: None,
        }
    }
    /// Whether it needs Control, and closes without it.
    pub fn controls(&self) -> bool {
        matches!(
            self,
            Self::Write { .. } | Self::Set { .. } | Self::Options { .. } | Self::Command { .. }
        )
    }
    /// The text field that has the keys.
    pub fn field(&mut self) -> Option<&mut Field> {
        match self {
            Self::Write { field, .. } => Some(field),
            Self::Ports {
                fields, selected, ..
            } => fields.get_mut(*selected),
            Self::Stream(start) => start.field(),
            Self::Range {
                low, high, second, ..
            } => Some(if *second { high } else { low }),
            Self::Command {
                value, name, focus, ..
            } => match focus {
                Focus::Value => Some(value),
                Focus::Name => Some(name),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The part of a command dialog that has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Value,
    Name,
    Cancel,
    Send,
}
impl Focus {
    /// The parts of a dialog, in sequence. A critical command has no Send
    /// button: only the correct name and Enter send it.
    fn parts(critical: bool) -> &'static [Self] {
        if critical {
            &[Self::Value, Self::Name, Self::Cancel]
        } else {
            &[Self::Value, Self::Cancel, Self::Send]
        }
    }
    fn step(self, critical: bool, by: usize) -> Self {
        let parts = Self::parts(critical);
        let i = parts.iter().position(|p| *p == self).unwrap_or(0);
        parts[(i + by) % parts.len()]
    }
    pub fn next(self, critical: bool) -> Self {
        self.step(critical, 1)
    }
    pub fn previous(self, critical: bool) -> Self {
        self.step(critical, 2)
    }
}
