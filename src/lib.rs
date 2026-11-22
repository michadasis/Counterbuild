//! Counterbuild: a League of Legends overlay that tells you what to build
//! against the enemy team.

pub mod engine;
pub mod meta;
pub mod net;
pub mod timeutil;

#[cfg(test)]
mod testserver;
