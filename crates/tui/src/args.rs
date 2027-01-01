//! The start options.

pub const HELP: &str = "\
Monitor and control a device from a terminal.

Usage: dshub-tui [ADDRESS] [--udp] [--profile NAME] [--fps N] [--read-only]
                 [--ascii]

  ADDRESS         IP address of the device, with an optional port. Without it,
                  the program shows the devices on the network.
  --udp           Use UDP. The default is TCP.
  --profile NAME  Name of a DSHub Profile, or the path of a .dshub-profile file.
  --fps N         Highest number of pictures each second, 1 to 10. Default: 5.
  --read-only     Refuse Control, writes and commands.
  --ascii         Use only plain characters, for a font without braille or
                  signs. In a Linux console, this is automatic.
  --help          Show this text.
  --version       Show the version.

CAUTION: E_STOP in this program is not a safety device. A connection can be
late or can stop.";

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub address: Option<String>,
    pub udp: bool,
    pub profile: Option<String>,
    pub fps: u32,
    pub read_only: bool,
    pub ascii: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            address: None,
            udp: false,
            profile: None,
            fps: 5,
            read_only: false,
            ascii: false,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Run(Options),
    Help,
    Version,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Parsed, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        // `--name=value` and `--name value` are the same.
        let (name, mut inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg.as_str(), None),
        };
        let mut value = || {
            inline
                .take()
                .or_else(|| args.next())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match name {
            "--help" | "-h" => return Ok(Parsed::Help),
            "--version" | "-V" => return Ok(Parsed::Version),
            "--udp" => options.udp = true,
            "--read-only" => options.read_only = true,
            "--ascii" => options.ascii = true,
            "--profile" => options.profile = Some(value()?),
            "--fps" => {
                options.fps = value()?
                    .parse()
                    .ok()
                    .filter(|n| (1..=10).contains(n))
                    .ok_or("--fps needs a number from 1 to 10")?;
            }
            _ if name.starts_with('-') => return Err(format!("Unknown option {name}")),
            _ if options.address.is_some() => {
                return Err(format!(
                    "Only one address is possible, but there is also {arg}"
                ))
            }
            _ => options.address = Some(arg.clone()),
        }
        if inline.is_some() {
            return Err(format!("{name} has no value"));
        }
    }
    Ok(Parsed::Run(options))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(text: &str) -> Result<Parsed, String> {
        parse(text.split_whitespace().map(String::from))
    }

    #[test]
    fn the_options_can_be_in_any_sequence() {
        let wanted = Options {
            address: Some("10.0.0.21:22009".into()),
            udp: true,
            profile: Some("CNC".into()),
            fps: 10,
            read_only: true,
            ascii: false,
        };
        for text in [
            "10.0.0.21:22009 --udp --profile CNC --fps 10 --read-only",
            "--read-only --fps=10 --profile=CNC --udp 10.0.0.21:22009",
        ] {
            assert_eq!(run(text), Ok(Parsed::Run(wanted.clone())));
        }
        assert_eq!(run(""), Ok(Parsed::Run(Options::default())));
        assert_eq!(run("--help"), Ok(Parsed::Help));
        assert_eq!(run("--version"), Ok(Parsed::Version));
    }

    #[test]
    fn a_wrong_option_is_an_error() {
        // A wrong spelling of --read-only must not start with Control possible.
        for text in [
            "--readonly",
            "--read-only=no",
            "--fps 0",
            "--fps 11",
            "--fps",
            "--profile",
            "a b",
        ] {
            assert!(run(text).is_err(), "{text}");
        }
    }
}
