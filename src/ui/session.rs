//! The session of the desktop application: the shared session of
//! `dshub-core`, the data stream of the Stream pane and the file dialogs.
use super::stream_pane::Live;
pub use dshub_core::session::*;
use dshub_core::{
    model::{Preferences, Profile, Space},
    runtime::Event,
    session,
};
use std::{
    ops::{Deref, DerefMut},
    sync::{Arc, Mutex},
};

/// Where a picked file's contents should go once the dialog completes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportTarget {
    Profile,
    CommandMap { pane: String },
    Map { pane: String, space: Space },
    Recording { pane: String },
    Values { pane: String, space: Space },
    StreamFlags,
}
type Imports = Arc<Mutex<Vec<(ImportTarget, Result<String, String>)>>>;
pub struct Session {
    /// The data stream. It is before the core session, which owns the runtime:
    /// at the end, the stream uses the runtime to tell the device that it
    /// leaves.
    pub stream: Live,
    imports: Imports,
    received_imports: Vec<(ImportTarget, Result<String, String>)>,
    core: session::Session,
}
impl Deref for Session {
    type Target = session::Session;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}
impl DerefMut for Session {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}
impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}
impl Session {
    pub fn new() -> Self {
        let core = session::Session::new();
        Self {
            stream: Live::new(core._runtime.handle()),
            imports: Default::default(),
            received_imports: vec![],
            core,
        }
    }
    /// Takes the backend events and the picked files; returns how many events
    /// there were.
    pub fn drain(&mut self, p: &Profile, prefs: &Preferences) -> usize {
        let drained = self.core.drain(p, prefs);
        let mut imports = self.imports.lock().unwrap_or_else(|e| e.into_inner());
        self.received_imports.append(&mut imports);
        drained
    }
    /// Takes a completed file pick for `target`, if one has arrived.
    pub fn take_import(&mut self, target: &ImportTarget) -> Option<Result<String, String>> {
        let i = self
            .received_imports
            .iter()
            .position(|(t, _)| t == target)?;
        Some(self.received_imports.remove(i).1)
    }
    /// Opens a native file picker without blocking the interface; the contents
    /// arrive through [`Session::take_import`].
    pub fn pick_file(&self, target: ImportTarget, filter: &str, extensions: &[&str]) {
        let dialog = rfd::AsyncFileDialog::new().add_filter(filter, extensions);
        let imports = self.imports.clone();
        let app = self.core.app.clone();
        self.core._runtime.spawn(async move {
            if let Some(file) = dialog.pick_file().await {
                let text = tokio::fs::read_to_string(file.path())
                    .await
                    .map_err(|e| e.to_string());
                imports
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((target, text));
                app.notify();
            }
        });
    }
    pub fn export(&self, content: impl Into<Vec<u8>>, name: &str, ext: &str) {
        let content = content.into();
        // The async dialog runs on the platform's required thread (the main
        // thread on macOS) without blocking the interface.
        let dialog = rfd::AsyncFileDialog::new()
            .set_file_name(name)
            .add_filter(ext, &[ext]);
        let app = self.core.app.clone();
        self.core._runtime.spawn(async move {
            if let Some(file) = dialog.save_file().await {
                if let Err(e) = tokio::fs::write(file.path(), content).await {
                    app.emit(Event::Error(e.to_string()));
                }
            }
        });
    }
}
