//! `read` against made-up game memory laid out as the game's code reads it, and
//! against a dump saved from the game.

use super::*;
use std::collections::HashMap;

const BASE: u64 = 0x1_4000_0000;
const DB: u64 = 0x2_0000_0000;

/// Memory from [`DB`] up, plus the globals.
struct Fake {
    globals: HashMap<u64, u64>,
    heap: Vec<u8>,
}

impl Fake {
    fn new() -> Self {
        Self {
            globals: HashMap::from([(BASE + DATABASE, DB)]),
            heap: vec![0; 0x10],
        }
    }

    /// Room for `len` zero bytes; returns the address.
    fn room(&mut self, len: usize) -> u64 {
        let address = DB + self.heap.len() as u64;
        self.heap
            .resize(self.heap.len() + len.next_multiple_of(16), 0);
        address
    }

    fn put(&mut self, address: u64, bytes: &[u8]) {
        let at = (address - DB) as usize;
        self.heap[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn put32(&mut self, address: u64, value: u32) {
        self.put(address, &value.to_le_bytes());
    }

    fn put64(&mut self, address: u64, value: u64) {
        self.put(address, &value.to_le_bytes());
    }

    fn hashes(&mut self, count_at: u64, hashes: &[u32]) {
        let list = self.room(hashes.len() * 4);
        for (i, &hash) in (0..).zip(hashes) {
            self.put32(list + i * 4, hash);
        }
        self.put32(count_at, hashes.len() as u32);
        self.put64(count_at + 4, list);
    }

    fn pointers(&mut self, count_at: u64, pointers: &[u64]) {
        let list = self.room(pointers.len() * 8);
        for (i, &pointer) in (0..).zip(pointers) {
            self.put64(list + i * 8, pointer);
        }
        self.put32(count_at, pointers.len() as u32);
        self.put64(count_at + 4, list);
    }

    fn entry(&mut self, key: u32, slot: u32, links: &[u32]) -> u64 {
        let (entry, meta) = (self.room(0x90), self.room(0xc0));
        self.put(entry + 0x19, &[1]);
        self.put32(entry + 0x20, key);
        self.put64(entry + 0x10, meta);
        self.put32(meta + 0x0c, slot);
        self.hashes(meta + 0x24, links);
        entry
    }

    /// A kit with a component before its parts.
    fn kit(&mut self, key: u32, parts: &[u32]) -> u64 {
        let entry = self.entry(key, 0x10, &[]);
        let holder = self.room(0x20);
        self.hashes(holder + 0x14, parts);
        let component = self.room(0x18);
        self.put64(component + 0x10, holder);
        let others = [self.room(0x18), self.room(0x18)];
        self.pointers(entry + 0x2c, &[others[0], others[1], component]);
        self.put(entry + 0x70, &[1, 2]);
        let types = self.room(16);
        self.put64(entry + 0x50, types);
        self.put32(types + 8, 0x07);
        self.put32(types + 12, CHILDREN);
        entry
    }

    /// Where an entry's record is.
    fn meta(&self, entry: u64) -> u64 {
        u64_at(&self.read(entry + 0x10, 8).unwrap(), 0)
    }

    /// A part with relations to others, each a kind and a hash.
    fn part(&mut self, key: u32, slot: u32, relations: &[(u32, u32)]) -> u64 {
        let entry = self.entry(key, slot, &[]);
        let types = self.room(relations.len() * 4);
        self.put64(entry + 0x50, types);
        let mut components = Vec::new();
        for (i, &(kind, other)) in (0..).zip(relations) {
            let (component, holder) = (self.room(0x18), self.room(0x20));
            self.put32(holder + 0x10, kind);
            self.put32(holder + 0x14, other);
            self.put64(component + 0x10, holder);
            self.put32(types + i * 4, RELATION);
            components.push(component);
        }
        self.pointers(entry + 0x2c, &components);
        entry
    }

    fn table(&mut self, rva: u64, entries: &[u64]) {
        let header = self.room(0x30);
        let offsets: Vec<u32> = entries.iter().map(|entry| (entry - DB) as u32).collect();
        self.hashes(header + 0x14, &offsets);
        self.globals.insert(BASE + rva, header);
    }

    fn read(&self, address: u64, len: usize) -> Option<Vec<u8>> {
        if let Some(value) = self.globals.get(&address) {
            return (len == 8).then(|| value.to_le_bytes().to_vec());
        }
        let at = usize::try_from(address.checked_sub(DB)?).ok()?;
        Some(self.heap.get(at..at.checked_add(len)?)?.to_vec())
    }

    fn dump(&self) -> Result<(Tables, String), String> {
        read(&|address, len| self.read(address, len), BASE)
    }
}

/// A car with a preset of a kit and a part.
fn sample() -> Fake {
    let mut game = Fake::new();
    let kit = game.kit(0x11, &[0x501, 0x502]);
    let paint = game.entry(0x44, 0x9999, &[]);
    let spoiler = game.part(0x55, 0x1234, &[(0, 0x44), (2, 0x9998)]);
    let preset = game.entry(0x77, 0, &[0x11, 0x55]);
    let record = game.meta(preset);
    game.put32(record + 0x10, 0xca);
    let car = game.entry(0xca, 0, &[]);
    let shops = game.meta(car) + 0xb8;
    game.put(shops, &[0b1000, 0b100]);
    game.table(ITEMS, &[kit, paint, spoiler]);
    game.table(CARS, &[car]);
    game.table(PRESETS, &[preset]);
    game
}

#[test]
fn the_tables_have_what_a_standout_follows_from() {
    let (tables, summary) = sample().dump().unwrap();
    assert_eq!(summary, "3 parts, 1 presets and 1 cars");
    assert_eq!(tables.items[&0x11].children, Some(vec![0x501, 0x502]));
    let part = &tables.items[&0x55];
    assert_eq!(
        (part.valid, part.slot, &part.children),
        (true, 0x1234, &None)
    );
    assert_eq!(part.relations, [(0, 0x44), (2, 0x9998)]);
    let preset = &tables.presets[&0x77];
    assert_eq!((preset.vehicle, &*preset.links), (0xca, &[0x11, 0x55][..]));
    let car = &tables.vehicles[&0xca];
    assert_eq!(car.shops, [3, 10]);
}

#[test]
fn a_part_that_cannot_be_read_is_counted() {
    let mut game = sample();
    let (kit, part) = (game.kit(0x11, &[0x501]), game.entry(0x44, 0x9999, &[]));
    let components = u64_at(&game.read(kit + 0x30, 8).unwrap(), 0);
    game.put64(components + 0x10, 0);
    game.table(ITEMS, &[kit, part]);
    let (tables, summary) = game.dump().unwrap();
    assert!(
        summary.ends_with(" (1 parts could not be read)"),
        "{summary}"
    );
    assert_eq!(Vec::from_iter(tables.items.keys()), [&0x44]);
}

#[test]
fn tables_written_out_read_back_the_same() {
    let (tables, _) = sample().dump().unwrap();
    assert_eq!(saved(&tables.to_text()), tables);
}

#[test]
fn tables_that_are_not_loaded_are_an_error() {
    let mut game = sample();
    game.globals.remove(&(BASE + CARS));
    let why = game.dump().err().unwrap();
    assert_eq!(why, "the car table can't be read; is the story loaded?");

    let mut game = sample();
    game.table(ITEMS, &[]);
    let why = game.dump().err().unwrap();
    assert_eq!(why, "the part table can't be read; is the story loaded?");

    let mut game = sample();
    game.globals.remove(&(BASE + PRESETS));
    let why = game.dump().err().unwrap();
    assert_eq!(why, "the preset table can't be read; is the story loaded?");
}

/// Any bytes may be garbage: nothing may panic or run on.
#[test]
fn garbage_is_survived() {
    let good = sample();
    let mut seed = 0x9e37_79b9_u64;
    for _ in 0..3000 {
        let mut game = Fake {
            globals: good.globals.clone(),
            heap: good.heap.clone(),
        };
        for _ in 0..12 {
            seed = seed.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(1);
            let at = (seed >> 20) as usize % game.heap.len();
            game.heap[at] = (seed >> 50) as u8;
        }
        let _ = game.dump();
    }
}

/// The tables a dump saved ([`Tables::to_text`]).
fn saved(text: &str) -> Tables {
    let hash = |word: &str| u32::from_str_radix(word, 16).unwrap();
    // The word after `name`, and the hashes in the brackets after it.
    let word = |line: &str, name: &str| {
        let (_, rest) = line.split_once(&format!(" {name} ")).unwrap();
        hash(rest.split(' ').next().unwrap())
    };
    let list = |line: &str, name: &str| {
        let (_, rest) = line.split_once(&format!(" {name} ["))?;
        let (list, _) = rest.split_once(']')?;
        Some(list.split_whitespace().map(hash).collect::<Vec<u32>>())
    };
    let mut tables = Tables::default();
    for line in text.lines() {
        let (kind, rest) = line.split_once(' ').unwrap();
        let key = hash(&rest[..8]);
        match kind {
            "preset" => {
                let (vehicle, links) = (word(line, "car"), list(line, "links").unwrap());
                tables.presets.insert(key, Preset { vehicle, links });
            }
            "car" => {
                let shops = list(line, "shops").unwrap();
                tables.vehicles.insert(key, Vehicle { shops });
            }
            _ => {
                let relations = line.split(" relation ").skip(1).map(|rest| {
                    let (kind, other) = rest.split_once(':').unwrap();
                    (kind.parse().unwrap(), hash(other))
                });
                let item = Item {
                    valid: word(line, "valid") == 1,
                    slot: word(line, "slot"),
                    children: list(line, "parts"),
                    relations: relations.collect(),
                };
                tables.items.insert(key, item);
            }
        }
    }
    tables
}

/// The crate's `standouts.toml` is what a dump from the game gives:
/// `TABLES=<tables.txt> cargo test --features debug-tools -- --ignored`. With
/// `WRITE=<path>`, also writes the file.
#[test]
#[ignore = "needs a dump from the game"]
fn the_built_in_standouts_are_those_of_a_dump() {
    use crate::dump::standouts::{list, to_file};
    let text = std::fs::read_to_string(std::env::var("TABLES").unwrap()).unwrap();
    let (standouts, notes) = list(&saved(&text), crate::catalog::BUILT_IN);
    let file = to_file(&standouts);
    if let Ok(path) = std::env::var("WRITE") {
        std::fs::write(path, &file).unwrap();
    }
    assert_eq!(notes, Vec::<String>::new());
    assert!(file == include_str!("../../../standouts.toml"));
}
