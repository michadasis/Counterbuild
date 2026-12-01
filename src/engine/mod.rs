//! Item scoring against the live game. No I/O, no platform code.

mod archetype;
mod augments;
mod catalog;
mod features;
mod game;
mod profile;
mod recommend;
mod stats;
mod traits;

pub use archetype::Archetype;
pub use catalog::{Catalog, Champion, Extras, Item};
pub use features::*;
pub use game::{parse_live_game, LiveGame, LiveItem, LivePlayer, LivePlayerSelf};
pub use profile::{Context, EnemyProfile};
pub use recommend::{AugmentCard, BuyAdvice, EnemyView, Meta, Options, Pick, Result};
pub use stats::{Stat, Stats};
pub use traits::Trait;

/// Decodes JSON where a null or a missing field means the zero value, so
/// incomplete data from the game or Data Dragon still loads.
pub(crate) fn nd<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    use serde::Deserialize;
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[cfg(test)]
mod tests;
