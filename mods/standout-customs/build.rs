//! Turns `standouts.toml` into Rust (`$OUT_DIR/standouts.rs`, included by
//! `src/catalog.rs`), so the built-in standouts are compiled in and the
//! default build carries no TOML parser. `standouts_file`'s tests check them.

use std::fmt::Write;

include!("src/catalog_raw.rs");

/// A hash as a Rust literal, `0x3967_a50a`.
fn hex(value: u32) -> String {
    format!("0x{:04x}_{:04x}", value >> 16, value & 0xffff)
}

fn main() {
    println!("cargo::rerun-if-changed=standouts.toml");
    println!("cargo::rerun-if-changed=src/catalog_raw.rs");
    let text = std::fs::read_to_string("standouts.toml").expect("read standouts.toml");
    let file: File = toml::from_str(&text).unwrap_or_else(|e| panic!("standouts.toml: {e}"));
    let mut all: Vec<u32> = file.standout.iter().flat_map(|s| s.parts.clone()).collect();
    all.sort_unstable();
    all.dedup();
    let place = |part| {
        let at = all.binary_search(part).expect("every part is in it");
        u16::try_from(at).expect("standouts.toml has over 65536 different parts")
    };
    let table: Vec<String> = all.iter().map(|&part| hex(part)).collect();
    let mut out = format!(
        "/// Each part of the built-in standouts, once.\n\
         static PARTS: &[u32] = &[{}];\n\n\
         /// The built-in standouts: `standouts.toml`, turned into Rust by `build.rs`.\n\
         pub static BUILT_IN: &[Standout] = &[\n",
        table.join(", "),
    );
    for s in &file.standout {
        let parts: Vec<String> = s.parts.iter().map(|part| place(part).to_string()).collect();
        let _ = write!(
            out,
            "    Standout {{\n        name: {:?},\n        \
             car: {:?},\n        model: {:?},\n        \
             shop: {},\n        preset: {},\n        kit: {},\n        \
             parts: Parts::BuiltIn(&[{}]),\n    }},\n",
            s.name,
            s.car,
            s.model,
            hex(s.shop),
            hex(s.preset),
            hex(s.kit),
            parts.join(", "),
        );
    }
    out.push_str("];\n");
    let path =
        std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("standouts.rs");
    std::fs::write(&path, out).expect("write standouts.rs");
    // What a dump's file starts with (`src/dump/standouts.rs`).
    let (header, _) = text
        .split_once("\n[[standout]]")
        .expect("standouts.toml has no standouts");
    std::fs::write(path.with_file_name("standouts_header.txt"), header)
        .expect("write standouts_header.txt");
}
