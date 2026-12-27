pub mod ui;

// The core modules stay addressable at the crate root for existing callers.
pub use dshub_core::{
    backend, commands, communicator, dashboard_kit, diagnostics, map_files, model, poll,
    profile_compat, runtime, scanner, showcase_dashboard, types,
};
