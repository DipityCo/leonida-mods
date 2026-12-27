//! Reads the game's tables of vehicle parts, cars and presets, as far as the
//! standouts follow from them.
//!
//! The layouts come from the game's own code (build 1.0.2.1): the handlers of
//! `_GET_MOD_ITEMS_FOR_SLOT`, `_GET_VEHICLE_CHILD_MOD_ITEMS` and
//! `_GET_SHOP_TYPES_FOR_VEHICLE_ITEM`, and from VISE's `native_items.cpp`.

use super::standouts::{Item, Preset, Tables, Vehicle};
use std::fmt::Write as _;

/// Copies `len` bytes at an address, or `None` if they are not all readable.
type Copy<'a> = &'a dyn Fn(u64, usize) -> Option<Vec<u8>>;

// Globals, relative to the executable's base.
/// What table offsets are relative to.
const DATABASE: u64 = 0x0ab8_3ec0;
const ITEMS: u64 = 0x0ab8_3eb8;
const CARS: u64 = 0x0a92_2f20;
const PRESETS: u64 = 0x0a92_2f18;

/// The kind of component that holds an item's child items.
const CHILDREN: u32 = 0x1b;
/// The kind of component that holds a part's relation to another.
const RELATION: u32 = 0x3a;

const MAX_ENTRIES: usize = 1 << 20;
const MAX_LIST: usize = 1 << 16;

/// The tables, and how much is in them. `base`: where the executable is loaded.
pub fn read(copy: Copy<'_>, base: u64) -> Result<(Tables, String), String> {
    let game = Game { copy, base };
    let items = game.table("part", ITEMS)?;
    let cars = game.table("car", CARS)?;
    let presets = game.table("preset", PRESETS)?;

    let mut tables = Tables::default();
    for &(key, entry) in &presets {
        tables.presets.insert(key, game.preset(entry));
    }
    for &(key, entry) in &cars {
        let shops = game.specialists(entry);
        tables.vehicles.insert(key, Vehicle { shops });
    }
    let mut unreadable = 0;
    for &(key, entry) in &items {
        match game.item(entry) {
            Some(item) => _ = tables.items.insert(key, item),
            None => unreadable += 1,
        }
    }

    let mut summary = format!(
        "{} parts, {} presets and {} cars",
        items.len(),
        presets.len(),
        cars.len()
    );
    if unreadable > 0 {
        let _ = write!(summary, " ({unreadable} parts could not be read)");
    }
    Ok((tables, summary))
}

impl Tables {
    /// A line for each preset, car and part.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (key, Preset { vehicle, links }) in &self.presets {
            let links = join(links);
            let _ = writeln!(text, "preset {key:08x} car {vehicle:08x} links [{links}]");
        }
        for (key, Vehicle { shops }) in &self.vehicles {
            let _ = writeln!(text, "car {key:08x} shops [{}]", join(shops));
        }
        for (key, item) in &self.items {
            let (valid, slot) = (u8::from(item.valid), item.slot);
            let _ = write!(text, "item {key:08x} valid {valid} slot {slot:08x}");
            if let Some(children) = &item.children {
                let _ = write!(text, " parts [{}]", join(children));
            }
            for (kind, other) in &item.relations {
                let _ = write!(text, " relation {kind}:{other:08x}");
            }
            text.push('\n');
        }
        text
    }
}

struct Game<'a> {
    copy: Copy<'a>,
    base: u64,
}

impl Game<'_> {
    fn global(&self, rva: u64) -> Option<u64> {
        let bytes = (self.copy)(self.base + rva, 8)?;
        Some(u64_at(&bytes, 0)).filter(|&address| address != 0)
    }

    /// The key and address of each of a table's entries.
    fn table(&self, name: &str, rva: u64) -> Result<Vec<(u32, u64)>, String> {
        let load = || {
            let database = self.global(DATABASE)?;
            let header = (self.copy)(self.global(rva)?, 0x20)?;
            let count = u32_at(&header, 0x14) as usize;
            if !(1..=MAX_ENTRIES).contains(&count) {
                return None;
            }
            let offsets = (self.copy)(u64_at(&header, 0x18), count * 4)?;
            let entries = (0..count).filter_map(|i| {
                let offset = u32_at(&offsets, i * 4);
                let entry = database + u64::from(offset);
                let key = (offset != 0).then(|| (self.copy)(entry + 0x20, 4))??;
                Some((u32_at(&key, 0), entry))
            });
            Some(entries.collect())
        };
        load().ok_or_else(|| format!("the {name} table can't be read; is the story loaded?"))
    }

    /// The `width`-byte elements of the list `holder` describes: a u32 count
    /// and a pointer 4 bytes after it.
    fn list(&self, holder: &[u8], count_at: usize, width: usize) -> Vec<u64> {
        let count = u32_at(holder, count_at) as usize;
        if count == 0 || count > MAX_LIST {
            return Vec::new();
        }
        let Some(bytes) = (self.copy)(u64_at(holder, count_at + 4), count * width) else {
            return Vec::new();
        };
        (0..count)
            .map(|i| match width {
                4 => u64::from(u32_at(&bytes, i * 4)),
                _ => u64_at(&bytes, i * 8),
            })
            .collect()
    }

    /// The list of hashes whose count is at `count_at`.
    fn hashes(&self, holder: &[u8], count_at: usize) -> Vec<u32> {
        let list = self.list(holder, count_at, 4);
        list.into_iter().map(|key| key as u32).collect()
    }

    /// `len` bytes of an entry's record: its slot, shops and links.
    fn record_bytes(&self, entry: u64, len: usize) -> Option<Vec<u8>> {
        let pointer = (self.copy)(entry + 0x10, 8)?;
        (self.copy)(u64_at(&pointer, 0), len)
    }

    fn meta(&self, entry: u64) -> Option<Vec<u8>> {
        self.record_bytes(entry, 0x48)
    }

    /// The shop types that specialize in the car at `entry` (`0x04aaca30`).
    fn specialists(&self, entry: u64) -> Vec<u32> {
        let record = self.record_bytes(entry, 0xbe);
        record.map_or_else(Vec::new, |record| shop_types(&record[0xb8..]))
    }

    fn preset(&self, entry: u64) -> Preset {
        let record = self.meta(entry).unwrap_or_else(|| vec![0; 0x48]);
        Preset {
            vehicle: u32_at(&record, 0x10),
            links: self.hashes(&record, 0x24),
        }
    }

    /// The kinds and addresses of an item's components.
    fn components(&self, entry: &[u8]) -> Vec<(u32, u64)> {
        let mut components = self.list(entry, 0x2c, 8);
        components.drain(..usize::from(entry[0x70]).min(components.len()));
        let kinds = u64_at(entry, 0x50).wrapping_add(4 * u64::from(entry[0x71]));
        let Some(kinds) = (self.copy)(kinds, components.len() * 4) else {
            return Vec::new();
        };
        let kinds = kinds.chunks_exact(4).map(|kind| u32_at(kind, 0));
        kinds.zip(components).collect()
    }

    /// What a component holds: its first 0x20 bytes.
    fn holder(&self, component: u64) -> Option<Vec<u8>> {
        let component = (self.copy)(component, 0x18)?;
        (self.copy)(u64_at(&component, 0x10), 0x20)
    }

    /// `None` if some of it can't be read.
    fn item(&self, address: u64) -> Option<Item> {
        let (entry, record) = ((self.copy)(address, 0x80)?, self.meta(address)?);
        let mut item = Item {
            valid: entry[0x19] == 1,
            slot: u32_at(&record, 0x0c),
            ..Item::default()
        };
        for (kind, component) in self.components(&entry) {
            if kind == CHILDREN {
                let holder = self.holder(component)?;
                let children = self.hashes(&holder, 0x14);
                if children.len() != u32_at(&holder, 0x14) as usize {
                    return None;
                }
                item.children = Some(children);
            } else if kind == RELATION {
                let holder = self.holder(component)?;
                let relation = (u32_at(&holder, 0x10), u32_at(&holder, 0x14));
                item.relations.push(relation);
            }
        }
        Some(item)
    }
}

/// The shop types whose flags are set.
fn shop_types(flags: &[u8]) -> Vec<u32> {
    (0..48)
        .filter(|&shop| flags[shop as usize / 8] & (1 << (shop % 8)) != 0)
        .collect()
}

fn join(hashes: &[u32]) -> String {
    let hashes: Vec<String> = hashes.iter().map(|hash| format!("{hash:08x}")).collect();
    hashes.join(" ")
}

fn bytes_at<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    std::array::from_fn(|i| bytes[at + i])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes_at(bytes, at))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes_at(bytes, at))
}

#[cfg(test)]
mod tests;
