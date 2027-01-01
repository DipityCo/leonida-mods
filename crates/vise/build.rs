//! With the `natives` feature: compiles VISE's native catalog
//! (`profiles/natives.<build>.json` in the submodule `vendor/VISE`) into
//! `vise::natives`, one `Native` constant per native, by namespace, each with
//! its signature if `natives/signatures.txt` gives one.
//!
//! Both files are checked as they are read: one catalog, a plain build
//! string, `NAMESPACE::NAME` names that are Rust identifiers, no name twice,
//! hashes and handler addresses in range, and signatures only of natives in
//! the catalog and types the crate has. A file that fails a check fails the
//! build.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Catalog {
    build: String,
    #[serde(default)]
    notes: String,
    natives: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    hash: String,
    name: String,
    rva: String,
}

const CATALOG: &str = "vendor/VISE/profiles/natives.1.0.2.1.json";
const SIGNATURES: &str = "natives/signatures.txt";

/// The types a signature may use for anything: a parameter, the result, or
/// what an `In<>` or `Out<>` points at.
const VALUES: [&str; 5] = ["u32", "i32", "u64", "f32", "bool"];
/// As [`VALUES`]. A parameter or the result may also be an `Option` of one: in
/// memory the game has no such type.
const HANDLES: [&str; 4] = ["NativeHandle", "Entity", "Ped", "Vehicle"];

/// A native's entry in `signatures.txt`.
struct Signature {
    docs: Vec<String>,
    /// `(vehicle: Vehicle, slot: u32) -> u32`
    text: String,
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={CATALOG}");
    println!("cargo:rerun-if-changed={SIGNATURES}");
    if std::env::var_os("CARGO_FEATURE_NATIVES").is_none() {
        return;
    }
    let text = std::fs::read_to_string(CATALOG).unwrap_or_else(|e| {
        panic!("reading {CATALOG}: {e}. Is VISE there? Run `git submodule update --init`")
    });
    let catalog: Catalog = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{CATALOG}: {e}"));
    let text =
        std::fs::read_to_string(SIGNATURES).unwrap_or_else(|e| panic!("reading {SIGNATURES}: {e}"));
    let signatures = signatures(&text).unwrap_or_else(|e| panic!("{SIGNATURES}: {e}"));
    let rust = generate(&catalog, signatures).unwrap_or_else(|e| panic!("{CATALOG}: {e}"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("natives.rs");
    std::fs::write(&out, rust).unwrap_or_else(|e| panic!("writing {}: {e}", out.display()));
}

fn is_ident(s: &str, first_upper: bool) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let first_ok = if first_upper {
        first.is_ascii_uppercase()
    } else {
        first.is_ascii_alphabetic() || first == '_'
    };
    first_ok && s != "_" && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn hex(s: &str) -> Option<u64> {
    u64::from_str_radix(s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?, 16).ok()
}

/// The signatures in `text`, by native name. Errors give the line.
fn signatures(text: &str) -> Result<BTreeMap<String, Signature>, String> {
    let mut found = BTreeMap::new();
    let mut docs = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(doc) = line.strip_prefix("///") {
            docs.push(doc.trim().to_string());
        } else if !line.is_empty() && !line.starts_with('#') {
            let at = |e| format!("line {}: {e}", n + 1);
            let (name, text) = signature(line).map_err(at)?;
            let docs = std::mem::take(&mut docs);
            if found.insert(name, Signature { docs, text }).is_some() {
                return Err(at("this native has a signature already".into()));
            }
        }
    }
    if !docs.is_empty() {
        return Err("docs with no signature after them".into());
    }
    Ok(found)
}

/// `NAMESPACE::NAME(parameter: Type, ...) -> Type`, as the name and the rest.
fn signature(line: &str) -> Result<(String, String), String> {
    let (name, rest) = line.split_once('(').ok_or("no `(`")?;
    let (params, ret) = rest.split_once(')').ok_or("no `)`")?;
    let mut text = Vec::new();
    for param in params.split(',').filter(|p| !p.trim().is_empty()) {
        let (name, ty) = param
            .split_once(':')
            .ok_or_else(|| format!("no type for {param:?}"))?;
        let (name, ty) = (name.trim(), ty.trim());
        if !is_ident(name, false) {
            return Err(format!("unexpected parameter name {name:?}"));
        }
        text.push(format!("{name}: {}", known_type(ty, true)?));
    }
    let text = format!("({})", text.join(", "));
    let text = match ret.trim() {
        "" => text,
        ret => {
            let ty = ret.strip_prefix("->").ok_or("expected `->` after `)`")?;
            format!("{text} -> {}", known_type(ty.trim(), false)?)
        }
    };
    Ok((name.trim().to_string(), text))
}

/// `ty`, if a parameter (or else the result) may have that type.
fn known_type(ty: &str, parameter: bool) -> Result<&str, String> {
    let is_value = |ty| VALUES.contains(&ty) || HANDLES.contains(&ty);
    let target = ["In<", "Out<"]
        .iter()
        .find_map(|p| ty.strip_prefix(p)?.strip_suffix('>'));
    let pointer = match target {
        Some("CStr") => ty.starts_with("In<"),
        Some("StatId" | "Array") => true,
        Some(target) => is_value(target),
        None => false,
    };
    let maybe = ty
        .strip_prefix("Option<")
        .and_then(|ty| ty.strip_suffix('>'));
    let maybe_handle = maybe.is_some_and(|ty| HANDLES.contains(&ty));
    if is_value(ty) || maybe_handle || (parameter && pointer) {
        Ok(ty)
    } else {
        Err(format!("unexpected type {ty:?} here"))
    }
}

fn generate(
    catalog: &Catalog,
    mut signatures: BTreeMap<String, Signature>,
) -> Result<String, String> {
    let build = &catalog.build;
    if build.is_empty() || !build.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(format!("unexpected build {build:?}"));
    }
    let mut spaces: BTreeMap<&str, BTreeMap<&str, String>> = BTreeMap::new();
    let mut all = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for native in &catalog.natives {
        let name = native.name.as_str();
        let (space, short) = name
            .split_once("::")
            .filter(|(space, short)| is_ident(space, true) && is_ident(short, false))
            .ok_or_else(|| format!("unexpected name {name:?}"))?;
        if !space.chars().all(|c| !c.is_ascii_lowercase()) {
            return Err(format!("unexpected namespace in {name:?}"));
        }
        if !seen.insert(name) {
            return Err(format!("{name} listed twice"));
        }
        let hash = hex(&native.hash).filter(|&h| h != 0);
        let rva = hex(&native.rva).filter(|&r| r != 0 && r < 1 << 32);
        let (Some(hash), Some(rva)) = (hash, rva) else {
            return Err(format!("{name}: hash or rva missing or out of range"));
        };
        let native = format!(
            "Native::new(\"{name}\", NativeHash(0x{hash:016X})).with_handler(0x{rva:08X}, BUILD)"
        );
        let item = match signatures.remove(name) {
            None => {
                all.insert(format!("{name},"));
                format!("    pub const {short}: Native = {native};\n")
            }
            Some(Signature { docs, text }) => {
                all.insert(format!("{name}.untyped(),"));
                let mut item = format!("    /// `{text}`\n");
                if !docs.is_empty() {
                    item.push_str("    ///\n");
                }
                for line in &docs {
                    let _ = writeln!(item, "    /// {line}");
                }
                let _ = writeln!(
                    item,
                    "    // SAFETY: as `signatures.txt` has it.\n    \
                     pub const {short}: Native<fn{text}> =\n        \
                     unsafe {{ {native}.with_signature() }};"
                );
                item
            }
        };
        spaces.entry(space).or_default().insert(short, item);
    }
    if !signatures.is_empty() {
        let names: Vec<&String> = signatures.keys().collect();
        return Err(format!("{SIGNATURES} has natives not in it: {names:?}"));
    }

    let count = catalog.natives.len();
    let notes = catalog.notes.replace(['\n', '\r'], " ");
    let mut out = String::new();
    let _ = write!(
        out,
        "// Generated by build.rs from {CATALOG} ({count} natives, build {build}).\n\
         // The catalog is VISE's (https://github.com/letilav0/VISE), MIT licence:\n\
         // Copyright (c) 2026 letilav0. Its notes: {notes}\n\n\
         #[allow(unused_imports)]\n\
         use crate::rage::{{Array, StatId}};\n\
         #[allow(unused_imports)]\n\
         use crate::{{Entity, In, Native, NativeHandle, NativeHash, Out, Ped, Vehicle}};\n\
         #[allow(unused_imports)]\n\
         use std::ffi::CStr;\n\n\
         /// The game build every handler address here is for.\n\
         pub const BUILD: &str = \"{build}\";\n"
    );
    for (space, natives) in &spaces {
        let _ = write!(
            out,
            "\n/// `{space}::` natives.\npub mod {space} {{\n    \
             #[allow(unused_imports)]\n    use super::*;\n"
        );
        out.extend(natives.values().map(String::as_str));
        out.push_str("}\n");
    }
    out.push_str(
        "\n/// Every native above, by namespace and name.\npub const ALL: &[Native] = &[\n",
    );
    for native in &all {
        let _ = writeln!(out, "    {native}");
    }
    out.push_str("];\n");
    Ok(out)
}
