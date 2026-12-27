//! Standouts files (the format is described at the top of the crate's
//! `standouts.toml`): reading, checking and writing them. `debug-tools` builds
//! read the player's, `standout-customs/standouts.toml`, when the plugin loads
//! and again on [`load`], so a change can be tried without a rebuild.
//!
//! Every standout is checked on its own; one that fails is left out with the
//! reason, and the rest are used. The built-in ones are checked by this
//! module's tests, so the default build carries no checks.

use crate::catalog::{BUILT_IN, Standout};
use std::fmt::Write;

mod raw {
    include!("catalog_raw.rs");
}

/// What `VISE::_VEHICLE_KIT_ADD` takes at most: a name's bytes, parts, and
/// shop types.
const MAX_NAME: usize = 255;
const MAX_PARTS: usize = 256;
const SHOP_TYPES: u32 = 48;

/// The standouts of one file, each checked: `Err` holds the standout's name
/// (or position) and why it was left out. What is read is never freed, as in
/// [`Parts::from`](crate::catalog::Parts).
fn parse(text: &str) -> Result<Vec<Result<Standout, String>>, String> {
    let file: raw::File = toml::from_str(text).map_err(|e| e.to_string())?;
    let standouts = file.standout.into_iter().enumerate();
    Ok(standouts
        .map(|(n, raw)| {
            let standout = Standout {
                name: raw.name.leak(),
                car: raw.car.leak(),
                model: raw.model.leak(),
                shop: raw.shop,
                preset: raw.preset,
                kit: raw.kit,
                parts: raw.parts.into(),
            };
            match check(&standout) {
                Ok(()) => Ok(standout),
                Err(why) if standout.name.is_empty() => Err(format!("standout #{}: {why}", n + 1)),
                Err(why) => Err(format!("{}: {why}", standout.name)),
            }
        })
        .collect())
}

/// Why `s` cannot be sold, if it cannot.
pub fn check(s: &Standout) -> Result<(), String> {
    for (field, words) in [("name", s.name), ("car", s.car)] {
        if words.is_empty() || words.chars().any(char::is_control) {
            return Err(format!("{field} is empty or has control characters"));
        }
    }
    let name = s.display_name();
    if name.len() > MAX_NAME {
        return Err(format!("\"{name}\" is over {MAX_NAME} bytes"));
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if s.model.is_empty() || s.model.len() > MAX_NAME || !s.model.chars().all(plain) {
        return Err("model is not a name in the game's files".into());
    }
    if s.shop >= SHOP_TYPES {
        return Err(format!("no shop type {:#x}", s.shop));
    }
    if s.preset == 0 || s.kit == 0 {
        return Err("preset and kit must not be 0".into());
    }
    let mut sorted = s.parts.to_vec();
    if sorted.is_empty() || sorted.len() > MAX_PARTS || sorted.contains(&0) {
        return Err(format!("parts must be 1-{MAX_PARTS} parts, none of them 0"));
    }
    sorted.sort_unstable();
    sorted.dedup();
    if sorted.len() != s.parts.len() {
        return Err("a part is listed twice".into());
    }
    Ok(())
}

/// The built-in standouts and those of the player's file, `text`. One with the
/// preset of an earlier one takes its place, whatever either is called. With a
/// note per standout changed that way or left out.
fn merge(text: &str) -> Result<(Vec<Standout>, Vec<String>), String> {
    let mut list = BUILT_IN.to_vec();
    let mut notes = Vec::new();
    for read in parse(text)? {
        let standout = match read {
            Ok(standout) => standout,
            Err(why) => {
                notes.push(format!("{why}; left out"));
                continue;
            }
        };
        match list.iter_mut().find(|s| s.preset == standout.preset) {
            Some(before) if *before == standout => {}
            Some(before) => {
                notes.push(format!(
                    "{} takes the place of an earlier entry",
                    standout.display_name()
                ));
                *before = standout;
            }
            None => list.push(standout),
        }
    }
    Ok((list, notes))
}

/// `standout` as a `[[standout]]` block.
pub fn to_toml(standout: &Standout) -> String {
    let quote = |words: &str| format!("\"{}\"", words.replace('\\', "\\\\").replace('"', "\\\""));
    let s = standout;
    let mut out = String::from("[[standout]]\n");
    let _ = writeln!(out, "name = {}", quote(s.name));
    let _ = writeln!(out, "car = {}", quote(s.car));
    let _ = writeln!(out, "model = {}", quote(s.model));
    let _ = writeln!(out, "shop = {:#x}", s.shop);
    let _ = writeln!(out, "preset = {:#010x}", s.preset);
    let _ = writeln!(out, "kit = {:#010x}", s.kit);
    let parts = s.parts.to_vec();
    let _ = writeln!(out, "# {} parts.\nparts = [", parts.len());
    for line in parts.chunks(8) {
        let hashes: Vec<String> = line.iter().map(|p| format!("{p:#010x},")).collect();
        let _ = writeln!(out, "    {}", hashes.join(" "));
    }
    out.push_str("]\n");
    out
}

#[cfg(feature = "debug-tools")]
pub use players::{dir, load};

/// The player's file.
#[cfg(feature = "debug-tools")]
mod players {
    use super::merge;
    use crate::catalog;
    use std::path::PathBuf;

    /// Where the tools' files go: `standout-customs` in the game's folder.
    pub fn dir() -> PathBuf {
        let game = std::env::current_dir().unwrap_or_default();
        game.join("standout-customs")
    }

    /// Reads the player's file, if there is one, and puts its standouts in use
    /// beside the built-in ones. Returns a note per standout replaced or left
    /// out. If the file cannot be read, the standouts in use stay.
    pub fn load() -> Result<Vec<String>, String> {
        let path = dir().join("standouts.toml");
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(err) => return Err(format!("{}: {err}", path.display())),
        };
        let (list, notes) = merge(&text).map_err(|why| format!("{}: {why}", path.display()))?;
        catalog::replace(list);
        Ok(notes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standout(name: &'static str, preset: u32) -> Standout {
        Standout {
            name,
            car: "Emerus",
            model: "emerus",
            shop: 2,
            preset,
            kit: preset + 1,
            parts: Vec::from_iter(1..=20).into(),
        }
    }

    #[test]
    fn the_built_in_standouts_are_the_file_and_can_be_sold() {
        let read = parse(include_str!("../standouts.toml")).unwrap();
        let read: Vec<Standout> = read.into_iter().map(Result::unwrap).collect();
        assert_eq!(read, BUILT_IN);
        for (n, s) in read.iter().enumerate() {
            let twice = read[..n].iter().any(|other| other.preset == s.preset);
            assert!(!twice, "{} is in the file twice", s.display_name());
        }
    }

    #[test]
    fn standouts_written_out_read_back_the_same() {
        let quoted = standout("The \"Big\" \\ One", 7);
        let text = to_toml(&quoted) + "\n" + &to_toml(&standout("Royal Ruby", 9));
        let (list, notes) = merge(&text).unwrap();
        assert_eq!(
            list[BUILT_IN.len()..],
            [quoted, standout("Royal Ruby", 9)],
            "{text}"
        );
        assert_eq!(notes, Vec::<String>::new());
    }

    #[test]
    fn a_later_standout_takes_the_place_of_the_one_of_its_preset() {
        let text = to_toml(&standout("Black Widow", 7)) + &to_toml(&standout("Honeycomb", 9));
        let again = standout("Widow", 7);
        let (list, notes) = merge(&(text + &to_toml(&again))).unwrap();
        assert_eq!(
            list[BUILT_IN.len()..],
            [again, standout("Honeycomb", 9)],
            "in its place, whatever it is called now"
        );
        assert_eq!(notes, ["Widow Emerus takes the place of an earlier entry"]);
        // A copy of the built-in file changes nothing.
        let same = merge(include_str!("../standouts.toml")).unwrap();
        assert_eq!(same, (BUILT_IN.to_vec(), vec![]));
    }

    #[test]
    fn a_bad_standout_is_left_out_and_the_rest_are_used() {
        let good = standout("Seaspray", 7);
        let mut twice = good;
        twice.parts = vec![5, 6, 5].into();
        let (list, notes) = merge(&(to_toml(&good) + &to_toml(&twice))).unwrap();
        assert_eq!(list.last(), Some(&good), "the good one stays");
        assert_eq!(list.len(), BUILT_IN.len() + 1);
        assert_eq!(notes, ["Seaspray: a part is listed twice; left out"]);

        let refused = |change: fn(&mut Standout)| {
            let mut bad = good;
            change(&mut bad);
            check(&bad).unwrap_err()
        };
        assert!(refused(|s| s.name = "x".repeat(255).leak()).contains("over 255 bytes"));
        assert!(refused(|s| s.model = "the emerus").contains("model"));
        assert!(refused(|s| s.shop = 48).contains("shop type 0x30"));
        assert!(refused(|s| s.kit = 0).contains("kit"));
        assert!(refused(|s| s.parts = vec![].into()).contains("parts"));
    }

    #[test]
    fn a_file_with_an_unknown_field_is_refused_whole() {
        let text = to_toml(&standout("Hung", 7)) + "\n[standout.row]\npurchase = 1\n";
        assert!(merge(&text).unwrap_err().contains("unknown field `row`"));
    }
}
