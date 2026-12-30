//! Has VISE sell each discovered standout as a Full Kit of its own
//! (`VISE::_VEHICLE_KIT_ADD`): the game then lists it, prices it and fits it
//! as it does its own kits, with no hook of ours.
//!
//! They are added when their car gets to the Customs that sells them. A kit
//! stays until the game is restarted and takes one of the 256 items VISE has for
//! all mods together, and there are about as many standouts.
//!
//! A standout is discovered when the game's compendium has its kit item. The
//! stat `kitcollected` won't do: some standouts have none.

use crate::catalog::{self, Standout};
use crate::shop::Shop;
use vise::natives::{PLAYER, VEHICLE};
use vise::{EventInbox, Host, NativeInvoker, VehicleKit, VehicleKitError, VehicleShopVisit, joaat};

/// The story's player, and vehicles, as the compendium numbers them.
const STORY_PLAYER: i32 = 0;
const VEHICLES: i32 = 3;

/// `joaat("tracker")`: the tracker is no part of a look, so kits leave it out.
pub const TRACKER_SLOT: u32 = 0x8c57_0222;

/// The slots for loose props, each with the game's own part for none. A kit
/// leaves a slot alone that it has no part for, and with it what is in there.
const NO_PROPS: [(u32, u32); 3] = [
    (joaat("propset_exterior"), 0x5eca_4156),
    (joaat("cargo"), 0x8f04_67fe),
    (joaat("propset_interior"), 0xf3fb_68e3),
];

/// What the shop says of every standout.
const DESCRIPTION: &str = "A part-for-part replica of a one-of-a-kind ride seen around Leonida.";

/// VISE's event for a vehicle at a Customs, sent once its garage door opens
/// (`vise:vehicle_shop`, VISE's `docs/abi.md`).
static VISITS: EventInbox = EventInbox::new(VehicleShopVisit::EVENT);

/// Puts the discovered standouts of each car at a Customs on sale.
#[derive(Debug, Default)]
pub struct Kits {
    /// The presets of those dealt with: on sale, or refused.
    done: Vec<u32>,
    /// The presets of those the log has as not discovered yet.
    told: Vec<u32>,
}

/// Has VISE tell of cars at a Customs, as the plugin loads.
pub fn start(host: Host) {
    if let Err(why) = host.subscribe(&VISITS) {
        log::error!("standouts can't be sold: VISE's events can't be listened to: {why}");
    }
}

impl Kits {
    /// Fails if VISE or the game can't do it at all.
    pub fn tick(&mut self, natives: NativeInvoker<'_>, shop: &mut Shop) -> vise::Result<()> {
        for event in VISITS.drain() {
            let visit = match event.parse() {
                Ok(visit) => visit,
                Err(why) => {
                    log::warn!("a car at a Customs was missed: {why}");
                    continue;
                }
            };
            if catalog::standouts().iter().any(|s| sells(&visit, s)) {
                shop.visit();
            }
            self.sell(natives, &visit)?;
        }
        Ok(())
    }

    fn sell(&mut self, natives: NativeInvoker<'_>, visit: &VehicleShopVisit) -> vise::Result<()> {
        for standout in catalog::standouts().iter().filter(|s| sells(visit, s)) {
            if self.done.contains(&standout.preset) {
                continue;
            }
            let name = standout.display_name();
            if !crate::SKIP_PROGRESSION && !discovered(natives, standout.kit)? {
                if !self.told.contains(&standout.preset) {
                    log::info!("{name} is not on sale: you haven't discovered it yet");
                    self.told.push(standout.preset);
                }
                continue;
            }
            let parts = parts_to_sell(natives, standout)?;
            let kit = VehicleKit {
                id: kit_id(standout),
                vehicle: standout.model,
                shop_types: &[standout.shop],
                name: &name,
                description: Some(DESCRIPTION),
                parts: &parts,
            };
            match natives.add_vehicle_kit(&kit) {
                Ok(()) => log::info!("{name} is on sale, with {} parts", parts.len()),
                // Tried again at the next event: there is one a second while
                // the shop asks for the car's parts.
                Err(VehicleKitError::NotReady) => return Ok(()),
                Err(VehicleKitError::Call(why)) => return Err(why),
                Err(why) => log::warn!("{name} is NOT on sale: {why}"),
            }
            self.done.push(standout.preset);
        }
        Ok(())
    }
}

/// Whether the kit of `standout` is for this car, and sold at this Customs.
fn sells(visit: &VehicleShopVisit, standout: &Standout) -> bool {
    visit.is_vehicle(standout.model) && visit.shop_types.contains(&standout.shop)
}

/// The parts of `standout` that its kit holds: all but the tracker, and one for
/// no loose props wherever it has none.
fn parts_to_sell(natives: NativeInvoker<'_>, standout: &Standout) -> vise::Result<Vec<u32>> {
    let mut parts = Vec::with_capacity(standout.parts.len() + NO_PROPS.len());
    let mut no_props = NO_PROPS.to_vec();
    for part in standout.parts.iter() {
        let slot = natives.call(VEHICLE::_GET_VEHICLE_MOD_ITEM_SLOT, part)?;
        if slot != TRACKER_SLOT {
            parts.push(part);
        }
        no_props.retain(|&(props, _)| props != slot);
    }
    parts.extend(no_props.iter().map(|&(_, none)| none));
    Ok(parts)
}

/// Whether the compendium of the save being played has the standout of `kit`.
fn discovered(natives: NativeInvoker<'_>, kit: u32) -> vise::Result<bool> {
    let has = PLAYER::_GET_HAS_PLAYER_DISCOVERED_CHARACTER_NAME_SP;
    natives.call(has, (STORY_PLAYER, VEHICLES, kit))
}

/// The id of a standout's kit: our own, and the same every time, as a kit VISE
/// has already gets these parts instead.
fn kit_id(standout: &Standout) -> u32 {
    joaat(&format!("standout_customs_{:08x}", standout.preset))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vise::testing::FakeGame;

    #[test]
    fn the_tracker_slot_is_its_name() {
        assert_eq!(joaat("tracker"), TRACKER_SLOT);
    }

    #[test]
    fn a_visit_sells_the_cars_own_standouts() {
        let names = |model: &str, shops: &[u32]| -> Vec<String> {
            let visit = VehicleShopVisit {
                vehicle: joaat(&format!("{model}_base_spec")),
                shop_types: shops.to_vec(),
            };
            let all = catalog::standouts().iter();
            all.filter(|s| sells(&visit, s))
                .map(Standout::display_name)
                .collect()
        };
        let emerus = names("emerus", &[2, 11, 16]);
        assert_eq!(emerus.len(), 5);
        assert!(emerus.iter().all(|name| name.ends_with(" Emerus")));
        // None at another shop, or for a car without any.
        assert!(names("emerus", &[10, 11, 16]).is_empty());
        assert!(names("nothing", &[2, 11, 16]).is_empty());
    }

    #[test]
    fn a_kit_takes_off_the_props_its_look_has_none_of() {
        let [exterior, cargo, interior] = NO_PROPS;
        let look = &catalog::standouts()[0];
        let own: Vec<u32> = look.parts.iter().collect();

        let game = FakeGame::new();
        let mut parts = own.clone();
        parts.extend([exterior.1, cargo.1, interior.1]);
        assert_eq!(parts_to_sell(game.natives(), look), Ok(parts));

        // Its first part is a tracker now, and its second one has props outside.
        let (tracker, skull) = (own[0], own[1]);
        game.on(
            VEHICLE::_GET_VEHICLE_MOD_ITEM_SLOT,
            move |(part,)| match part {
                _ if part == tracker => TRACKER_SLOT,
                _ if part == skull => exterior.0,
                _ => 0,
            },
        );
        let mut parts = own[1..].to_vec();
        parts.extend([cargo.1, interior.1]);
        assert_eq!(parts_to_sell(game.natives(), look), Ok(parts));
    }

    #[test]
    fn each_standout_has_a_kit_of_its_own() {
        let mut kits: Vec<u32> = catalog::standouts().iter().map(kit_id).collect();
        kits.sort_unstable();
        kits.dedup();
        assert_eq!(kits.len(), catalog::standouts().len());
    }
}
