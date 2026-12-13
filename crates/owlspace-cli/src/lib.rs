//! Local state foundation for the OwlSpace command-line program and Machine daemon.

pub mod state;

pub mod daemon;

mod harnesses;
pub use harnesses::default_channel;
