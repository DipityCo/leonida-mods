//! Keeps the player's car right at a mod shop, where a standout's loose props come
//! and go as kits are shown.

use crate::props;
use vise::natives::{ENTITY, PED, PLAYER};
use vise::{NativeHandle, NativeInvoker, Result};

#[derive(Debug, Default)]
pub struct Shop {
    /// The player's, also once they got out of it.
    car: Option<NativeHandle>,
    /// The car has been to a shop.
    visited: bool,
}

impl Shop {
    /// The player's car is at a shop that sells standouts for it.
    pub fn visit(&mut self) {
        self.visited = true;
    }

    pub fn tick(&mut self, natives: NativeInvoker<'_>) -> Result<()> {
        let car = match players_car(natives)?.or(self.car) {
            Some(car) if natives.call(ENTITY::DOES_ENTITY_EXIST, car)? => Some(car),
            _ => None,
        };
        if car != self.car {
            *self = Self {
                car,
                ..Self::default()
            };
        }
        match car {
            Some(car) if self.visited => props::allow(natives, car),
            _ => Ok(()),
        }
    }
}

/// The vehicle the player is in.
pub fn players_car(natives: NativeInvoker<'_>) -> Result<Option<NativeHandle>> {
    match natives.call(PLAYER::PLAYER_PED_ID, ())? {
        Some(player) => natives.call(PED::GET_VEHICLE_PED_IS_USING, (player, false)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use vise::natives::PROPSET;
    use vise::testing::FakeGame;

    const PLAYER: NativeHandle = NativeHandle { lo: 1, hi: 0 };
    const CAR: NativeHandle = NativeHandle { lo: 2, hi: 0 };
    const OTHER_CAR: NativeHandle = NativeHandle { lo: 3, hi: 0 };

    #[test]
    fn only_a_car_at_its_shop_gets_room_for_props_and_only_once() {
        let players = Cell::new(CAR);
        let room = Cell::new(0);
        let game = FakeGame::new();
        game.on(PLAYER::PLAYER_PED_ID, |()| Some(PLAYER));
        game.on(PED::GET_VEHICLE_PED_IS_USING, |_| Some(players.get()));
        game.on(ENTITY::DOES_ENTITY_EXIST, |_| true);
        game.on(PROPSET::_GET_NUM_VEHICLE_PROP_SETS, |_| room.get());
        game.on(PROPSET::_ADD_PROP_SET_FOR_VEHICLE, |_| {
            room.set(room.get() + 1);
        });
        let mut shop = Shop::default();
        shop.tick(game.natives()).unwrap();
        assert_eq!(room.get(), 0);
        shop.visit();
        shop.tick(game.natives()).unwrap();
        shop.tick(game.natives()).unwrap();
        assert_eq!(room.get(), 1);

        players.set(OTHER_CAR);
        room.set(0);
        shop.tick(game.natives()).unwrap();
        assert_eq!(room.get(), 0, "this one has been to no shop");
    }
}
