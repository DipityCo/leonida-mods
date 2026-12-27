//! The car the preset menu changes, and putting its parts back.

use crate::game::Game;
use vise::{NativeHandle, Result};

/// What the menu needs from a vehicle. [`GameCar`] is the game's; tests use a
/// fake.
pub trait Car {
    fn exists(&mut self) -> Result<bool>;
    /// The fitted parts.
    fn installed(&mut self) -> Result<Vec<u32>>;
    fn apply_preset(&mut self, preset: u32) -> Result<()>;
    fn add(&mut self, item: u32) -> Result<()>;
    fn remove(&mut self, item: u32) -> Result<()>;
}

/// Puts `car` back to exactly the parts in `baseline`: removes parts that are
/// not in it, then re-fits any that are missing.
pub fn restore_to(car: &mut impl Car, baseline: &[u32]) -> Result<()> {
    let current = car.installed()?;
    for item in except(&current, baseline) {
        car.remove(item)?;
    }
    for item in except(baseline, &current) {
        car.add(item)?;
    }
    Ok(())
}

/// The parts in `these` and not in `those`, in order.
pub fn except(these: &[u32], those: &[u32]) -> Vec<u32> {
    let mut left = these.to_vec();
    left.retain(|part| !those.contains(part));
    left
}

/// A vehicle in the game, for this tick.
#[derive(Debug)]
pub struct GameCar<'a> {
    pub game: Game<'a>,
    pub vehicle: NativeHandle,
}

impl Car for GameCar<'_> {
    fn exists(&mut self) -> Result<bool> {
        self.game.exists(self.vehicle)
    }

    fn installed(&mut self) -> Result<Vec<u32>> {
        self.game.mod_items_on(self.vehicle)
    }

    fn apply_preset(&mut self, preset: u32) -> Result<()> {
        self.game.apply_preset(self.vehicle, preset)
    }

    fn add(&mut self, item: u32) -> Result<()> {
        self.game.add_mod(self.vehicle, item)
    }

    fn remove(&mut self, item: u32) -> Result<()> {
        self.game.remove_mod(self.vehicle, item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_car::FakeCar;
    use vise::Error;

    #[test]
    fn restoring_changes_only_what_differs() {
        let mut car = FakeCar::new(&[1, 3, 4]);
        restore_to(&mut car, &[1, 2, 3]).unwrap();
        assert_eq!(car.parts, [1, 3, 2]);
        assert_eq!(car.log, ["remove 0x4", "add 0x2"]);
    }

    #[test]
    fn a_list_that_cannot_be_read_changes_nothing() {
        let mut car = FakeCar::new(&[1, 2]);
        car.list_broken = true;
        let why = restore_to(&mut car, &[1, 3]).unwrap_err();
        assert_eq!(why, Error::Unavailable);
        assert_eq!(car.log, Vec::<String>::new());
    }
}
