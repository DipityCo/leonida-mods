//! The standouts the mod sells as Full Kits. They are compiled in: `build.rs`
//! turns this crate's `standouts.toml` into [`BUILT_IN`], so the default build
//! reads no file. `debug-tools` builds add the player's (`standouts_file`).

use vise::joaat;

include!(concat!(env!("OUT_DIR"), "/standouts.rs"));

/// A standout sold as a Full Kit; see the top of `standouts.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standout {
    pub name: &'static str,
    /// Its car's name in the game ("Emerus").
    pub car: &'static str,
    /// The car's name in the game's files ("emerus").
    pub model: &'static str,
    /// The Customs shop type that sells it.
    pub shop: u32,
    pub preset: u32,
    /// Its kit item: what the game's compendium has it as.
    pub kit: u32,
    /// Every part on the car with its preset.
    pub parts: Parts,
}

/// The parts of a standout.
#[derive(Clone, Copy)]
pub enum Parts {
    /// A built-in one's: where each is in [`PARTS`], as most are in several
    /// standouts.
    BuiltIn(&'static [u16]),
    #[cfg(any(test, feature = "debug-tools"))]
    Listed(&'static [u32]),
}

impl Parts {
    pub fn len(self) -> usize {
        match self {
            Self::BuiltIn(places) => places.len(),
            #[cfg(any(test, feature = "debug-tools"))]
            Self::Listed(parts) => parts.len(),
        }
    }

    pub fn iter(self) -> impl Iterator<Item = u32> {
        (0..self.len()).map(move |at| match self {
            Self::BuiltIn(places) => PARTS[usize::from(places[at])],
            #[cfg(any(test, feature = "debug-tools"))]
            Self::Listed(parts) => parts[at],
        })
    }

    #[cfg(any(test, feature = "debug-tools"))]
    pub fn to_vec(self) -> Vec<u32> {
        self.iter().collect()
    }
}

/// The parts are never freed, which a tools build can afford.
#[cfg(any(test, feature = "debug-tools"))]
impl From<Vec<u32>> for Parts {
    fn from(parts: Vec<u32>) -> Self {
        Self::Listed(parts.leak())
    }
}

impl PartialEq for Parts {
    fn eq(&self, other: &Self) -> bool {
        self.iter().eq(other.iter())
    }
}

impl Eq for Parts {}

impl std::fmt::Debug for Parts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl Standout {
    /// What Customs calls its kit, as the game names the others ("Royal Ruby
    /// Emerus").
    pub fn display_name(&self) -> String {
        format!("{} {}", self.name, self.car)
    }

    /// Whether it is of the model whose own item is `vehicle_item`.
    pub fn is_of(&self, vehicle_item: u32) -> bool {
        joaat(&format!("{}_base_spec", self.model)) == vehicle_item
    }
}

/// The standouts in use.
#[cfg(not(feature = "debug-tools"))]
pub fn standouts() -> &'static [Standout] {
    BUILT_IN
}

#[cfg(feature = "debug-tools")]
pub use with_players::{replace, standouts};

#[cfg(feature = "debug-tools")]
mod with_players {
    use super::{BUILT_IN, Standout};
    use std::sync::{Mutex, PoisonError};

    static IN_USE: Mutex<&[Standout]> = Mutex::new(BUILT_IN);

    /// The standouts in use.
    pub fn standouts() -> &'static [Standout] {
        *IN_USE.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Uses `list` from now on. It is never freed, which a tools build can
    /// afford: a list is small, and read again only on a hotkey.
    pub fn replace(list: Vec<Standout>) {
        *IN_USE.lock().unwrap_or_else(PoisonError::into_inner) = Box::leak(list.into_boxed_slice());
    }
}
