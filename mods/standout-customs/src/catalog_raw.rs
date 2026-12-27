// The standouts file as written, shared by `build.rs` (which turns the
// crate's `standouts.toml` into Rust) and, in `debug-tools` builds and
// tests, `standouts_file` (which reads the player's). Included with
// `include!`, so it has no `use` lines.

/// A standouts file.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    #[serde(default)]
    pub standout: Vec<RawStandout>,
}

/// One `[[standout]]`; see the top of `standouts.toml` for the fields.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawStandout {
    pub name: String,
    pub car: String,
    pub model: String,
    pub shop: u32,
    pub preset: u32,
    pub kit: u32,
    pub parts: Vec<u32>,
}
