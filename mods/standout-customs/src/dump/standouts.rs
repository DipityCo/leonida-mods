//! The standouts file the game's tables give: each look's parts and its car's
//! shop from the game, the rest from the file in use.

use crate::catalog::Standout;
use crate::report::except;
use crate::standouts_file::{check, to_toml};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

/// What the parts of a preset, and the shop of a car, follow from.
#[derive(Debug, Default, PartialEq)]
pub struct Tables {
    pub items: BTreeMap<u32, Item>,
    pub presets: BTreeMap<u32, Preset>,
    pub vehicles: BTreeMap<u32, Vehicle>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Item {
    pub valid: bool,
    pub slot: u32,
    /// The items it stands for, if it is a kit or a group.
    pub children: Option<Vec<u32>>,
    /// Each a kind and a slot or item; see [`Tables::parts_of`].
    pub relations: Vec<(u32, u32)>,
}

#[derive(Debug, PartialEq)]
pub struct Preset {
    pub vehicle: u32,
    pub links: Vec<u32>,
}

#[derive(Debug, PartialEq)]
pub struct Vehicle {
    /// The shop types that specialize in it (`_GET_SHOP_TYPES_FOR_VEHICLE_ITEM`).
    pub shops: Vec<u32>,
}

impl Tables {
    /// Every part on a car with `preset`, as the game works it out when it
    /// applies one (`0x03815be0`, `0x01698260`, `0x01698460`). It goes through
    /// the items the preset links to:
    /// - an item whose slot is taken already is left out;
    /// - an item with child items stands for those, last one first;
    /// - else its relations come first: kind 0 is another item to add before
    ///   it, kind 5 one to add after all others, kind 2 a slot to keep empty.
    fn parts_of(&self, preset: &Preset) -> Vec<u32> {
        let mut list = PartList::default();
        let mut next = preset.links.clone();
        while !next.is_empty() {
            for item in next {
                list.add(&self.items, item);
            }
            next = std::mem::take(&mut list.later);
        }
        list.parts
    }

    /// The Customs that specializes in a car. Type 0 is the one that takes any.
    fn shop_of(&self, vehicle: u32) -> Option<u32> {
        let shops = &self.vehicles.get(&vehicle)?.shops;
        shops.iter().copied().find(|&shop| shop != 0)
    }
}

#[derive(Default)]
struct PartList {
    parts: Vec<u32>,
    taken: HashSet<u32>,
    /// Items with children gone through. A second time would add nothing.
    opened: HashSet<u32>,
    later: Vec<u32>,
}

impl PartList {
    fn add(&mut self, items: &BTreeMap<u32, Item>, key: u32) {
        let valid = |key: u32| items.get(&key).filter(|item| item.valid);
        let Some(item) = valid(key).filter(|item| !self.taken.contains(&item.slot)) else {
            return;
        };
        if let Some(children) = &item.children {
            if self.opened.insert(key) {
                for &child in children.iter().rev() {
                    self.add(items, child);
                }
            }
            return;
        }
        self.taken.insert(item.slot);
        for &(kind, other) in &item.relations {
            match kind {
                0 => self.add(items, other),
                2 => {
                    self.taken.insert(other);
                }
                5 if valid(other).is_some() => self.later.push(other),
                _ => {}
            }
        }
        self.parts.push(key);
    }
}

/// The standouts `in_use` with the parts and shop the game has for them. With a
/// note for each that is changed or kept as it was.
pub fn list(tables: &Tables, in_use: &[Standout]) -> (Vec<Standout>, Vec<String>) {
    let mut list: Vec<Standout> = Vec::new();
    let mut notes = Vec::new();
    for old in in_use {
        let name = old.display_name();
        match renewed(tables, old) {
            Ok(new) => {
                notes.extend(change(old, &new).map(|what| format!("{name}: {what}")));
                list.push(new);
            }
            Err(why) => {
                notes.push(format!("{name}: kept as it was: {why}"));
                list.push(*old);
            }
        }
    }
    (list, notes)
}

/// `old` as the game's tables have it now.
fn renewed(tables: &Tables, old: &Standout) -> Result<Standout, String> {
    let preset = tables.presets.get(&old.preset);
    let preset = preset.ok_or("the game has no such preset")?;
    let new = Standout {
        parts: tables.parts_of(preset).into(),
        shop: tables.shop_of(preset.vehicle).unwrap_or(old.shop),
        ..*old
    };
    check(&new)?;
    Ok(new)
}

/// What is different in `new`, if anything.
fn change(old: &Standout, new: &Standout) -> Option<String> {
    let mut what = Vec::new();
    if new.shop != old.shop {
        what.push(format!("shop {:#x} instead of {:#x}", new.shop, old.shop));
    }
    if new.parts != old.parts {
        let [new, old] = [new, old].map(|s| s.parts.to_vec());
        what.push(format!(
            "{} parts more and {} fewer",
            except(&new, &old).len(),
            except(&old, &new).len()
        ));
    }
    (!what.is_empty()).then(|| what.join(", "))
}

/// `list` as a file to put in place of the crate's `standouts.toml`.
pub fn to_file(list: &[Standout]) -> String {
    let mut text = include_str!(concat!(env!("OUT_DIR"), "/standouts_header.txt")).to_owned();
    for standout in list {
        let _ = write!(text, "\n{}", to_toml(standout));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use vise::joaat;

    fn part(slot: u32, relations: &[(u32, u32)]) -> Item {
        Item {
            valid: true,
            slot,
            children: None,
            relations: relations.to_vec(),
        }
    }

    fn group(children: &[u32]) -> Item {
        Item {
            children: Some(children.to_vec()),
            ..part(0, &[])
        }
    }

    fn parts(items: Vec<(u32, Item)>, links: &[u32]) -> Vec<u32> {
        let tables = Tables {
            items: items.into_iter().collect(),
            ..Tables::default()
        };
        tables.parts_of(&Preset {
            vehicle: 0,
            links: links.to_vec(),
        })
    }

    #[test]
    fn a_slot_goes_to_the_first_part_for_it() {
        let items = vec![(1, part(10, &[])), (2, part(10, &[])), (3, part(11, &[]))];
        assert_eq!(parts(items, &[1, 2, 3, 99]), [1, 3]);
        let mut gone = part(10, &[]);
        gone.valid = false;
        assert_eq!(parts(vec![(1, gone), (2, part(10, &[]))], &[1, 2]), [2]);
    }

    #[test]
    fn a_group_stands_for_its_parts_last_one_first() {
        let items = vec![
            (1, part(10, &[])),
            (2, part(10, &[])),
            (3, part(11, &[])),
            (4, group(&[1, 2, 3])),
            // Never in the game, but must not run on.
            (5, group(&[5, 6, 1])),
            (6, group(&[5])),
        ];
        assert_eq!(parts(items, &[4, 5]), [3, 2]);
    }

    #[test]
    fn relations_add_parts_and_keep_slots_empty() {
        let items = vec![
            (1, part(10, &[(0, 2), (2, 12), (5, 4), (7, 99)])),
            (2, part(11, &[(0, 1)])),
            (3, part(12, &[])),
            (4, part(13, &[])),
            (5, part(14, &[])),
        ];
        assert_eq!(parts(items, &[1, 3, 5]), [2, 1, 5, 4]);
    }

    /// The Emerus with its five looks, each of one part.
    fn emerus() -> (Tables, Vec<Standout>) {
        let item = joaat("emerus_base_spec");
        let in_use: Vec<Standout> = crate::catalog::BUILT_IN
            .iter()
            .filter(|s| s.model == "emerus")
            .map(|s| Standout {
                parts: vec![1].into(),
                ..*s
            })
            .collect();
        let preset = |s: &Standout| {
            let links = vec![1];
            (
                s.preset,
                Preset {
                    vehicle: item,
                    links,
                },
            )
        };
        let tables = Tables {
            items: BTreeMap::from([(1, part(10, &[])), (2, part(11, &[]))]),
            presets: in_use.iter().map(preset).collect(),
            vehicles: BTreeMap::from([(item, Vehicle { shops: vec![2] })]),
        };
        (tables, in_use)
    }

    #[test]
    fn standouts_in_use_get_what_the_game_has() {
        let (mut tables, in_use) = emerus();
        assert_eq!(list(&tables, &in_use), (in_use.clone(), vec![]));

        tables.presets.remove(&in_use[0].preset);
        tables.presets.get_mut(&in_use[1].preset).unwrap().links = vec![2];
        tables.presets.get_mut(&in_use[2].preset).unwrap().links = vec![];
        for vehicle in tables.vehicles.values_mut() {
            vehicle.shops = vec![0, 3];
        }
        let (new, notes) = list(&tables, &in_use);
        assert_eq!(new[0], in_use[0]);
        assert_eq!((&new[1].parts, new[1].shop), (&vec![2].into(), 3));
        assert_eq!(new[2], in_use[2]);
        assert!(notes[0].ends_with("kept as it was: the game has no such preset"));
        assert!(notes[1].ends_with(": shop 0x3 instead of 0x2, 1 parts more and 1 fewer"));
        assert!(
            notes[2].contains("kept as it was: parts must be"),
            "{notes:?}"
        );

        // No Customs specializes in the car: the shop stays.
        for vehicle in tables.vehicles.values_mut() {
            vehicle.shops = vec![0];
        }
        assert_eq!(list(&tables, &in_use).0[1].shop, 2);
    }
}
