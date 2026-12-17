//! Sandboxed PDF decoding. All calls on `Worker` block and belong on a worker thread.
mod process;
mod worker;

pub use process::Worker;
pub(crate) use process::CANCELLED;
pub use worker::run_stdio;
