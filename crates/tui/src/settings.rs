//! The settings of the terminal application, in its own file. DSHub's own
//! settings and Profiles are never changed.
use crate::{
    plot::{self, Plot},
    stream,
};
use dshub_core::types::Ports;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The devices of the last connections, the newest first.
    pub recent: Vec<Recent>,
    /// The id of the last Profile.
    pub profile: Option<String>,
    /// The time between two automatic reads of a value.
    pub poll_ms: u64,
    /// The time between two samples of the plots.
    pub plot_ms: u64,
    /// The plots of each Profile, by its id.
    pub plots: BTreeMap<String, Vec<Plot>>,
    /// The Stream view: the last start dialog, the window and the channels.
    pub stream: dshub_core::stream_view::Settings,
    /// The ports for the scan and for an address with no port.
    pub ports: Ports,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            recent: vec![],
            profile: None,
            poll_ms: 500,
            plot_ms: 200,
            plots: BTreeMap::new(),
            stream: stream::default_settings(),
            ports: Ports::default(),
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    /// `ip:port`.
    pub address: String,
    pub udp: bool,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub profile: Option<String>,
    /// The time of the last connection, in ms.
    #[serde(default)]
    pub used: f64,
}
impl Settings {
    const RECENT: usize = 6;
    pub const POLL: [u64; 7] = [100, 200, 500, 1000, 2000, 5000, 10000];
    pub fn path() -> Option<PathBuf> {
        dshub_core::storage_dir().map(|dir| dir.join("tui").join("settings.json"))
    }
    /// The settings, or the default settings and the reason.
    pub fn load(path: &std::path::Path) -> (Self, Option<String>) {
        let result = match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str::<Self>(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        };
        match result {
            Ok(mut s) => {
                if !Self::POLL.contains(&s.poll_ms) {
                    s.poll_ms = Self::default().poll_ms;
                }
                if !plot::POLL.contains(&s.plot_ms) {
                    s.plot_ms = Self::default().plot_ms;
                }
                stream::check(&mut s.stream);
                s.ports = s.ports.checked();
                s.recent.truncate(Self::RECENT);
                (s, None)
            }
            Err(e) => (Self::default(), Some(format!("Settings not read: {e}"))),
        }
    }
    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        dshub_core::profile_store::write_atomically(path, &text)
    }
    pub fn remember(&mut self, device: Recent) {
        self.recent
            .retain(|d| !(d.address == device.address && d.udp == device.udp));
        self.recent.insert(0, device);
        self.recent.truncate(Self::RECENT);
    }
    /// The next shorter or longer time between two reads.
    pub fn change_poll(&mut self, longer: bool) {
        self.poll_ms = next(&Self::POLL, self.poll_ms, longer);
    }
    /// The same for the samples of the plots.
    pub fn change_plot(&mut self, longer: bool) {
        self.plot_ms = next(&plot::POLL, self.plot_ms, longer);
    }
}

fn next(times: &[u64], now: u64, longer: bool) -> u64 {
    let i = times.iter().position(|p| *p == now).unwrap_or(2);
    let i = if longer { i + 1 } else { i.saturating_sub(1) };
    times[i.min(times.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_a_broken_file_gives_the_default() {
        let dir = std::env::temp_dir().join(format!("dshub-tui-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert_eq!(Settings::load(&path), (Settings::default(), None));
        let mut settings = Settings::default();
        for n in 0..8 {
            settings.remember(Recent {
                address: format!("10.0.0.{n}:22009"),
                udp: false,
                name: None,
                profile: Some("default".into()),
                used: 1.,
            });
        }
        assert_eq!(settings.recent.len(), 6);
        assert_eq!(settings.recent[0].address, "10.0.0.7:22009");
        settings.change_poll(true);
        assert_eq!(settings.poll_ms, 1000);
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), (settings, None));
        std::fs::write(&path, "{ no").unwrap();
        let (loaded, problem) = Settings::load(&path);
        assert!(loaded == Settings::default() && problem.is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}
