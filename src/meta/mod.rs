//! Community build data (what players most often build) from OP.GG, turned
//! into item popularity for the engine.

mod augments;
mod extract;
mod mcp;
mod opgg;
mod repr;

pub use augments::{
    merge_augments, AugIcon, Augment, IconRef, DEFAULT_AUGMENT_PAGE_URL, DEFAULT_ICONS_URL,
    DEFAULT_NAMES_URL,
};
pub use opgg::{Logf, Provider, Request};

#[cfg(test)]
mod tests;
