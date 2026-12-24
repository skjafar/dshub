//! The fast data stream of a datastream device over UDP. It is separate from
//! the register connection: it has its own socket, task and memory.
pub mod protocol;
pub mod receiver;
pub mod record;
pub mod store;
