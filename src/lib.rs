//! Counterbuild: a League of Legends overlay that tells you what to build
//! against the enemy team.

/// The app version shown in the tray menu and sent as the user agent.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod app;
pub mod engine;
pub mod meta;
pub mod net;
pub mod render;
pub mod timeutil;

#[cfg(test)]
mod testserver;
