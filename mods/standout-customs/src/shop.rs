//! Keeps the player's car right at a mod shop. A shop refuses many cars with a
//! standout's look, its repair takes parts of the look off, and loose props come and
//! go as kits are shown.

use crate::catalog;
use crate::kits::TRACKER_SLOT;
use crate::look::Look;
use crate::props;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use vise::natives::{ENTITY, PED, PLAYER, VEHICLE};
use vise::rage::OutArray;
use vise::{Host, NativeInvoker, Result, Vehicle};

/// Whether the last part a script asked for was a tracker. A shop asks for the
/// tags of cars it refuses right after it; others ask for those tags too.
static ASKED_FOR_TRACKER: AtomicBool = AtomicBool::new(false);
/// `None` also for a car without standouts, which shops may still refuse.
static PLAYERS_CAR: Mutex<Option<Vehicle>> = Mutex::new(None);
/// Whether a shop just let the player's car in that it would have refused.
static LET_IN: AtomicBool = AtomicBool::new(false);

vise::native_hook! {
    static PART_IN_SLOT: VEHICLE::_GET_CURRENT_MOD_ITEM_IN_SLOT_ON_VEHICLE = |call, _, slot| {
        call.forward();
        ASKED_FOR_TRACKER.store(slot == TRACKER_SLOT, Ordering::Relaxed);
    };
}

vise::native_hook! {
    /// Tells a shop that the player's car has none of the tags.
    static HAS_TAG: VEHICLE::_DOES_VEHICLE_HAVE_ANY_TAG = |call, car, _| {
        call.forward();
        let is_shop = ASKED_FOR_TRACKER.swap(false, Ordering::Relaxed);
        if is_shop && call.result() == Some(true) && *PLAYERS_CAR.lock().unwrap() == Some(car) {
            call.set_result(false);
            LET_IN.store(true, Ordering::Relaxed);
        }
    };
}

/// Has shops let in cars with a standout's look, as the plugin loads.
pub fn start(host: Host) {
    let hooked = host.hook(&PART_IN_SLOT).and_then(|_| host.hook(&HAS_TAG));
    if let Err(why) = hooked {
        log::error!("mod shops may refuse standouts: {why}");
    }
}

#[derive(Debug, Default)]
pub struct Shop {
    /// The player's, also once they got out of it.
    car: Option<Vehicle>,
    /// The car has been to a shop.
    visited: bool,
    /// `None` until a shop lets the car in.
    look: Option<Look>,
}

impl Shop {
    /// The player's car is at a shop that sells standouts for it.
    pub fn visit(&mut self) {
        self.visited = true;
    }

    pub fn tick(&mut self, natives: NativeInvoker<'_>) -> Result<()> {
        // No tick comes between a shop's two questions, so this one was asked by
        // something else, such as VISE's menu.
        ASKED_FOR_TRACKER.store(false, Ordering::Relaxed);
        self.step(natives, LET_IN.swap(false, Ordering::Relaxed))
    }

    fn step(&mut self, natives: NativeInvoker<'_>, let_in: bool) -> Result<()> {
        let car = match players_car(natives)?.or(self.car) {
            Some(car) if natives.call(ENTITY::DOES_ENTITY_EXIST, car.into())? => Some(car),
            _ => None,
        };
        if car != self.car {
            *self = Self {
                car,
                ..Self::default()
            };
            *PLAYERS_CAR.lock().unwrap() = match car {
                Some(car) if has_standouts(natives, car)? => Some(car),
                _ => None,
            };
        }
        self.visited |= let_in;
        let Some(car) = car.filter(|_| self.visited) else {
            return Ok(());
        };
        props::allow(natives, car)?;
        if let_in {
            let look = self.look.get_or_insert_default();
            look.arrives(&parts_on(natives, car)?);
        }
        if let Some(look) = &mut self.look {
            for part in look.refit(&parts_on(natives, car)?) {
                // Fitted sooner, its old props would stay on next to the new ones.
                if !props::has_those_of(natives.host(), car, part) {
                    natives.call(VEHICLE::_ADD_MOD_ITEM_TO_VEHICLE, (car, part))?;
                }
            }
        }
        Ok(())
    }
}

fn has_standouts(natives: NativeInvoker<'_>, car: Vehicle) -> Result<bool> {
    let item = natives.call(VEHICLE::_GET_CURRENT_VEHICLE_ITEM, car)?;
    Ok(catalog::standouts().iter().any(|s| s.is_of(item)))
}

fn parts_on(natives: NativeInvoker<'_>, car: Vehicle) -> Result<Vec<u32>> {
    let mut parts = OutArray::new();
    natives.call(VEHICLE::_GET_MOD_ITEMS_ON_VEHICLE, (car, &mut parts))?;
    Ok(parts.hashes()?)
}

/// The vehicle the player is in.
pub fn players_car(natives: NativeInvoker<'_>) -> Result<Option<Vehicle>> {
    match natives.call(PLAYER::PLAYER_PED_ID, ())? {
        Some(player) => natives.call(PED::GET_VEHICLE_PED_IS_USING, (player, false)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use vise::joaat;
    use vise::natives::PROPSET;
    use vise::testing::FakeGame;
    use vise::{NativeHandle, Ped};

    const PLAYER: Ped = Ped(NativeHandle { lo: 1, hi: 0 });
    const CAR: Vehicle = Vehicle(NativeHandle { lo: 2, hi: 0 });
    const OTHER_CAR: Vehicle = Vehicle(NativeHandle { lo: 3, hi: 0 });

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

    #[test]
    fn a_car_has_standouts_by_its_model() {
        let item = Cell::new(joaat("emerus_base_spec"));
        let game = FakeGame::new();
        game.on(VEHICLE::_GET_CURRENT_VEHICLE_ITEM, |_| item.get());
        assert!(has_standouts(game.natives(), CAR).unwrap());
        item.set(joaat("nothing_base_spec"));
        assert!(!has_standouts(game.natives(), CAR).unwrap());
    }

    #[test]
    fn the_repair_is_undone_also_after_a_kit_was_shown() {
        const BODY: u32 = 1;
        const SKULL: u32 = 2;
        const KIT: u32 = 3;
        let on = RefCell::new(vec![BODY, SKULL]);
        let game = FakeGame::new();
        game.on(PLAYER::PLAYER_PED_ID, |()| Some(PLAYER));
        game.on(PED::GET_VEHICLE_PED_IS_USING, |_| Some(CAR));
        game.on(ENTITY::DOES_ENTITY_EXIST, |_| true);
        game.on(VEHICLE::_GET_MOD_ITEMS_ON_VEHICLE, |(_, list)| {
            list.answer(&on.borrow());
        });
        game.on(VEHICLE::_ADD_MOD_ITEM_TO_VEHICLE, |(_, part)| {
            on.borrow_mut().push(part);
        });
        let mut shop = Shop::default();
        shop.step(game.natives(), true).unwrap();
        let mut after = |parts: &[u32]| {
            *on.borrow_mut() = parts.to_vec();
            shop.step(game.natives(), false).unwrap();
            on.borrow().clone()
        };
        assert_eq!(after(&[BODY]), [BODY, SKULL], "the repair");
        assert_eq!(after(&[KIT]), [KIT], "a kit is shown");
        assert_eq!(after(&[BODY]), [BODY, SKULL], "back to the repaired car");
    }
}
