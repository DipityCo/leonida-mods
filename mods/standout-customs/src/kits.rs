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
use vise::natives::{PLAYER, VEHICLE};
use vise::{EventInbox, Host, NativeInvoker, VehicleKit, VehicleKitError, VehicleShopVisit, joaat};

/// The story's player, and vehicles, as the compendium numbers them.
const STORY_PLAYER: i32 = 0;
const VEHICLES: i32 = 3;

/// `joaat("tracker")`: the tracker is no part of a look, so kits leave it out.
pub const TRACKER_SLOT: u32 = 0x8c57_0222;

/// What the shop says of every standout.
const DESCRIPTION: &str = "A part-for-part replica of a one-of-a-kind ride seen around Leonida.";

/// VISE's event for a vehicle at a Customs, sent once its garage door opens
/// (`vise:vehicle_shop`, VISE's `docs/abi.md`).
static VISITS: EventInbox = EventInbox::new(VehicleShopVisit::EVENT);

/// Puts the discovered standouts of the car at a Customs on sale, one a tick.
#[derive(Debug, Default)]
pub struct Kits {
    /// The latest car at a Customs.
    visit: Option<VehicleShopVisit>,
    /// Where in the catalog to look for its next standout.
    next: usize,
    /// The presets of those dealt with: on sale, or refused.
    done: Vec<u32>,
    /// The presets of those the log has as not discovered yet.
    told: Vec<u32>,
    /// Whether VISE or the game can't do it at all.
    off: bool,
}

/// Has VISE tell of cars at a Customs, as the plugin loads.
pub fn start(host: Host) {
    if let Err(why) = host.subscribe(&VISITS) {
        log::error!("standouts can't be sold: VISE's events can't be listened to: {why}");
    }
}

impl Kits {
    /// Gives the kits of the latest car the parts the catalog has now, and the
    /// others' when they are next at a Customs.
    #[cfg(feature = "debug-tools")]
    pub fn start_over(&mut self) {
        *self = Self {
            visit: self.visit.take(),
            ..Self::default()
        };
    }

    pub fn tick(&mut self, natives: NativeInvoker<'_>) {
        for event in VISITS.drain() {
            match event.parse() {
                Ok(visit) => {
                    self.visit = Some(visit);
                    self.next = 0;
                }
                Err(why) => log::warn!("a car at a Customs was missed: {why}"),
            }
        }
        if self.off {
            return;
        }
        if let Err(why) = self.sell_next(natives) {
            log::error!(
                "standouts can't be sold: {why}. The mod needs a VISE that sells Full Kits of \
                 mods' own (VISE::_VEHICLE_KIT_ADD)"
            );
            self.off = true;
        }
    }

    fn sell_next(&mut self, natives: NativeInvoker<'_>) -> vise::Result<()> {
        let all = catalog::standouts();
        let Some(at) = self.next_in(all) else {
            self.next = all.len(); // nothing more until the next visit
            return Ok(());
        };
        let standout = &all[at];
        let name = standout.display_name();
        self.next = at + 1;
        if !crate::SKIP_PROGRESSION && !discovered(natives, standout.kit)? {
            if !self.told.contains(&standout.preset) {
                log::info!("{name} is not on sale: you haven't discovered it yet");
                self.told.push(standout.preset);
            }
            return Ok(());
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
            Err(VehicleKitError::NotReady) => {
                // Tried again at the next event: there is one a second while
                // the shop asks for the car's parts.
                self.next = all.len();
                return Ok(());
            }
            Err(VehicleKitError::Call(why)) => return Err(why),
            Err(why) => log::warn!("{name} is NOT on sale: {why}"),
        }
        self.done.push(standout.preset);
        Ok(())
    }

    /// Where in `all` the next standout this visit is about is.
    fn next_in(&self, all: &[Standout]) -> Option<usize> {
        let visit = self.visit.as_ref()?;
        (self.next..all.len())
            .find(|&at| sells(visit, &all[at]) && !self.done.contains(&all[at].preset))
    }
}

/// Whether the kit of `standout` is for this car, and sold at this Customs.
fn sells(visit: &VehicleShopVisit, standout: &Standout) -> bool {
    visit.is_vehicle(standout.model) && visit.shop_types.contains(&standout.shop)
}

/// The parts of `standout` that its kit holds: all but the tracker.
fn parts_to_sell(natives: NativeInvoker<'_>, standout: &Standout) -> vise::Result<Vec<u32>> {
    let mut parts = Vec::with_capacity(standout.parts.len());
    for part in standout.parts.iter() {
        let slot = natives.call(VEHICLE::_GET_VEHICLE_MOD_ITEM_SLOT, part)?;
        if slot != TRACKER_SLOT {
            parts.push(part);
        }
    }
    Ok(parts)
}

/// Whether the compendium of the save being played has the standout of `kit`.
fn discovered(natives: NativeInvoker<'_>, kit: u32) -> vise::Result<bool> {
    natives.call(
        PLAYER::_GET_HAS_PLAYER_DISCOVERED_CHARACTER_NAME_SP,
        (STORY_PLAYER, VEHICLES, kit),
    )
}

/// The id of a standout's kit: our own, and the same every time, as a kit VISE
/// has already gets these parts instead.
fn kit_id(standout: &Standout) -> u32 {
    joaat(&format!("standout_customs_{:08x}", standout.preset))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tracker_slot_is_its_name() {
        assert_eq!(joaat("tracker"), TRACKER_SLOT);
    }

    #[test]
    fn a_visit_sells_the_cars_own_standouts_each_once() {
        let all = catalog::standouts();
        let at = |model: &str, shops: &[u32]| Kits {
            visit: Some(VehicleShopVisit {
                vehicle: joaat(&format!("{model}_base_spec")),
                shop_types: shops.to_vec(),
            }),
            ..Kits::default()
        };
        let mut kits = at("emerus", &[2, 11, 16]);
        let mut names = Vec::new();
        while let Some(at) = kits.next_in(all) {
            names.push(all[at].display_name());
            kits.next = at + 1;
            kits.done.push(all[at].preset);
        }
        assert_eq!(names.len(), 5);
        assert!(names.iter().all(|name| name.ends_with(" Emerus")));
        // On the next visit there is nothing left.
        kits.next = 0;
        assert_eq!(kits.next_in(all), None);
        // Nor is there at another shop, for a car without any, or before a visit.
        assert_eq!(at("emerus", &[10, 11, 16]).next_in(all), None);
        assert_eq!(at("nothing", &[2, 11, 16]).next_in(all), None);
        assert_eq!(Kits::default().next_in(all), None);
    }

    #[test]
    fn each_standout_has_a_kit_of_its_own() {
        let mut kits: Vec<u32> = catalog::standouts().iter().map(kit_id).collect();
        kits.sort_unstable();
        kits.dedup();
        assert_eq!(kits.len(), catalog::standouts().len());
    }
}
