//! The part of DSHub that has no user interface: device communication, the
//! session, the model, Profiles, recordings and diagnostics.
pub mod backend;
pub mod diagnostics;
pub mod map_files;
pub mod model;
pub mod profile_compat;
pub mod profile_store;
pub mod recording;
pub mod runtime;
pub mod session;
mod storage;
pub mod stream_view;

mod cnc_dashboard;
pub mod dashboard_kit;
pub mod showcase_dashboard;

pub use backend::{commands, communicator, poll, scanner, types};
pub use storage::storage_dir;
