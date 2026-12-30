//! What the game says of the player's vehicle and its parts.
//!
//! It also compares the car with the closest standout's look. The game takes
//! some parts off again once the car leaves the shop or a save is loaded; a kit
//! with one of those is not shown as applied, and doesn't need it.

use crate::catalog::{self, Standout};
use crate::game::Game;
use crate::kits::TRACKER_SLOT;
use crate::names::hash_with_label;
use std::fmt::Write;
use vise::{NativeHandle, Result, joaat};

pub struct Report {
    pub text: String,
    pub summary: String,
}

/// Collects everything known about the player's current vehicle.
pub fn build(game: &Game<'_>) -> Result<Report> {
    let vehicle = game.players_vehicle()?;
    let model = game.entity_model(vehicle)?;
    let vehicle_item = game.current_vehicle_item(vehicle)?;
    let installed = game.mod_items_on(vehicle)?;
    let slots = game.mod_slots(vehicle)?;
    let presets = game.shop_presets(vehicle)?;

    let mut out = String::new();
    line(
        &mut out,
        format_args!("vehicle handle   {:#x}:{:#x}", vehicle.lo, vehicle.hi),
    );
    line(&mut out, format_args!("model (mm3-64)   {model:#018x}"));
    line(
        &mut out,
        format_args!("vehicle item     {}", hash_with_label(vehicle_item)),
    );

    if let Some(closest) = compare(game, vehicle)? {
        section(&mut out, "closest standout");
        for l in closest.lines(game, vehicle)? {
            line(&mut out, format_args!("{l}"));
        }
    }

    section(&mut out, &format!("installed parts ({})", installed.len()));
    for &item in &installed {
        line(&mut out, format_args!("{}", describe_item(game, item)?));
    }

    section(&mut out, &format!("slots ({})", slots.len()));
    for &slot in &slots {
        let current = game.current_mod_in_slot(vehicle, slot)?;
        line(
            &mut out,
            format_args!("{} current={current:#010x}", hash_with_label(slot)),
        );
    }

    section(&mut out, &format!("shop presets ({})", presets.len()));
    line(&mut out, format_args!("[{}]", join_hashes(&presets)));

    let summary = format!(
        "model {model:#018x}, vehicle item {vehicle_item:#010x}, {} parts, {} slots, {} presets",
        installed.len(),
        slots.len(),
        presets.len()
    );
    Ok(Report { text: out, summary })
}

/// One line about a mod item: slot, category, blocked flag and shop types.
fn describe_item(game: &Game<'_>, item: u32) -> Result<String> {
    let slot = game.mod_item_slot(item)?;
    let category = game.mod_item_category(item)?;
    let blocked = game.item_blocked(item)?;
    let shop_types = join_hashes(&game.shop_types_for_mod(item)?);
    Ok(format!(
        "{item:#010x} slot={} category={} blocked={blocked} shop_types=[{shop_types}]",
        hash_with_label(slot),
        hash_with_label(category),
    ))
}

/// The parts in `these` and not in `those`, in order.
pub fn except(these: &[u32], those: &[u32]) -> Vec<u32> {
    let mut left = these.to_vec();
    left.retain(|part| !those.contains(part));
    left
}

fn join_hashes(hashes: &[u32]) -> String {
    hashes
        .iter()
        .map(|h| format!("{h:#010x}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn section(out: &mut String, title: &str) {
    let _ = writeln!(out, "\n== {title}");
}

fn line(out: &mut String, args: std::fmt::Arguments<'_>) {
    let _ = writeln!(out, "{args}");
}

/// A car lacking no more parts of a look than this is taken to have it.
const MOSTLY: usize = 20;

/// How a car's parts differ from the look they are closest to.
#[derive(Debug)]
struct Closest {
    standout: &'static Standout,
    /// The look's parts that aren't on the car.
    lacking: Vec<u32>,
    /// The car's parts that aren't in the look.
    extra: Vec<u32>,
}

impl Closest {
    /// The one of `standouts` whose look `parts` are closest to.
    fn of(standouts: &[&'static Standout], parts: &[u32]) -> Option<Self> {
        standouts
            .iter()
            .map(|&standout| {
                let look = standout.parts.to_vec();
                Self {
                    standout,
                    lacking: except(&look, parts),
                    extra: except(parts, &look),
                }
            })
            .min_by_key(|closest| closest.lacking.len())
    }

    /// What the car lacks and has besides, a line each, with the slots.
    fn lines(&self, game: &Game<'_>, vehicle: NativeHandle) -> Result<Vec<String>> {
        let all = self.standout.parts.len();
        let mut lines = vec![format!(
            "{}: {} of its {all} parts are on the car, and {} others",
            self.standout.display_name(),
            all - self.lacking.len(),
            self.extra.len()
        )];
        if self.lacking.len() > MOSTLY {
            return Ok(lines);
        }
        for &part in &self.lacking {
            let slot = game.mod_item_slot(part)?;
            let there = match game.current_mod_in_slot(vehicle, slot)? {
                0 => "nothing".into(),
                other => format!("{other:#010x}"),
            };
            let kits = if slot == TRACKER_SLOT {
                "; kits leave it out"
            } else {
                ""
            };
            lines.push(format!(
                "  lacks {part:#010x}: slot {} has {there}{kits}",
                hash_with_label(slot)
            ));
        }
        for &part in self.extra.iter().take(MOSTLY) {
            let slot = hash_with_label(game.mod_item_slot(part)?);
            lines.push(format!("  has {part:#010x} besides, in slot {slot}"));
        }
        Ok(lines)
    }
}

/// How the parts on `vehicle` compare with the closest of its standouts.
/// `None` for a car without any.
fn compare(game: &Game<'_>, vehicle: NativeHandle) -> Result<Option<Closest>> {
    let standouts = standouts_of(game.current_vehicle_item(vehicle)?);
    if standouts.is_empty() {
        return Ok(None);
    }
    let parts = game.mod_items_on(vehicle)?;
    Ok(Closest::of(&standouts, &parts))
}

fn standouts_of(vehicle_item: u32) -> Vec<&'static Standout> {
    let of_car = |s: &&Standout| joaat(&format!("{}_base_spec", s.model)) == vehicle_item;
    catalog::standouts().iter().filter(of_car).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_look_missing_parts_is_still_the_closest() {
        let emerus = standouts_of(joaat("emerus_base_spec"));
        let drank = emerus.iter().find(|s| s.name == "Purple Drank").unwrap();
        let mut parts = drank.parts.to_vec();
        let gone = parts.split_off(parts.len() - 3);
        parts.push(7);
        let closest = Closest::of(&emerus, &parts).unwrap();
        assert_eq!(closest.standout, *drank);
        assert_eq!((closest.lacking, closest.extra), (gone, vec![7]));
        assert!(standouts_of(joaat("nothing_base_spec")).is_empty());
    }
}
