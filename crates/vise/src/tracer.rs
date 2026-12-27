//! VISE's live native tracer (`vise_core_get_native_tracer_bridge`, VISE's
//! `core/include/vise/native_tracer.hpp` and `docs/native-tracer.md`):
//! records the game's (and mods') native calls, with a per-native summary
//! that counts every call since the last clear and keeps each native's last
//! arguments and result, and a ring of the most recent calls.
//!
//! The tracer is VISE's process-wide singleton, exported by `vise_core.dll`
//! rather than passed to plugins; [`NativeTracer::find`] looks it up.
//! Recording every call slows the game, so turn it off when done.

use crate::{Error, NativeHash, Result};
use std::ffi::{c_char, c_void};

/// The bridge version this binding follows.
const API_VERSION: u32 = 1;

/// Who made a recorded call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceSource {
    GameScript,
    ViseMod,
    /// A source this crate does not know.
    Unknown(u32),
}

/// One recorded call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracedCall {
    /// Its place among the calls recorded, from 1.
    pub seq: u64,
    /// When, on the clock of C++'s `steady_clock`.
    pub timestamp_us: u64,
    pub hash: NativeHash,
    pub source: TraceSource,
    /// How many argument cells the call had.
    pub arg_count: u32,
    /// The first four of them.
    pub args: Vec<u64>,
    /// The first result cell.
    pub result: u64,
    /// The native's catalog name, if it has one.
    pub name: Option<String>,
}

/// One native's calls since the last clear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceSummary {
    pub hash: NativeHash,
    pub hit_count: u64,
    /// How many argument cells the last call had.
    pub arg_count: u32,
    /// The first four of them.
    pub last_args: Vec<u64>,
    /// The last call's first result cell.
    pub last_result: u64,
    /// The native's catalog name, if it has one.
    pub name: Option<String>,
}

/// The tracer's counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TraceStats {
    pub total_hits: u64,
    pub unique_hashes: u64,
    pub recorded_events: u64,
    pub retained_events: u64,
    pub enabled: bool,
    /// Whether the game-call hook is in, without which game calls cannot be
    /// recorded.
    pub game_hook_active: bool,
}

/// The bridge's own rows.
mod raw {
    use super::{NativeHash, TraceSource, c_char};

    /// `vise_native_trace_event_v1`.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct Event {
        pub seq: u64,
        pub timestamp_us: u64,
        pub hash: u64,
        pub source: u32,
        pub arg_count: u32,
        pub args: [u64; 4],
        pub result: u64,
        /// Whether `name` is empty.
        pub is_unnamed: u32,
        pub name: [c_char; 96],
    }

    /// `vise_native_trace_summary_v1`.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct Summary {
        pub hash: u64,
        pub hit_count: u64,
        pub arg_count: u32,
        /// Whether `name` is empty.
        pub is_unnamed: u32,
        pub last_args: [u64; 4],
        pub last_result: u64,
        pub name: [c_char; 96],
    }

    /// `vise_native_trace_stats_v1`.
    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct Stats {
        pub total_hits: u64,
        pub unique_hashes: u64,
        pub recorded_events: u64,
        pub retained_events: u64,
        pub enabled: u32,
        pub game_hook_active: u32,
    }

    /// The text of a NUL-terminated `name` field, if any.
    fn name_of(name: &[c_char; 96]) -> Option<String> {
        let bytes: Vec<u8> = name
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        (!bytes.is_empty()).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The cells of `args` the call had.
    fn args_of(args: &[u64; 4], count: u32) -> Vec<u64> {
        args[..(count as usize).min(4)].to_vec()
    }

    impl From<&Event> for super::TracedCall {
        fn from(row: &Event) -> Self {
            Self {
                seq: row.seq,
                timestamp_us: row.timestamp_us,
                hash: NativeHash(row.hash),
                source: match row.source {
                    1 => TraceSource::GameScript,
                    2 => TraceSource::ViseMod,
                    other => TraceSource::Unknown(other),
                },
                arg_count: row.arg_count,
                args: args_of(&row.args, row.arg_count),
                result: row.result,
                name: name_of(&row.name),
            }
        }
    }

    impl From<&Summary> for super::TraceSummary {
        fn from(row: &Summary) -> Self {
            Self {
                hash: NativeHash(row.hash),
                hit_count: row.hit_count,
                arg_count: row.arg_count,
                last_args: args_of(&row.last_args, row.arg_count),
                last_result: row.last_result,
                name: name_of(&row.name),
            }
        }
    }

    impl From<Stats> for super::TraceStats {
        fn from(stats: Stats) -> Self {
            Self {
                total_hits: stats.total_hits,
                unique_hashes: stats.unique_hashes,
                recorded_events: stats.recorded_events,
                retained_events: stats.retained_events,
                enabled: stats.enabled != 0,
                game_hook_active: stats.game_hook_active != 0,
            }
        }
    }
}

/// What [`NativeTracer::set_flags`] records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceFlags {
    /// Only natives the catalog has no name for.
    pub unnamed_only: bool,
    /// Calls made by game scripts.
    pub game: bool,
    /// Calls made by VISE mods.
    pub mods: bool,
    /// Records a native at most once per this many milliseconds; 0 records
    /// every call, so the event ring keeps their order.
    pub deduplicate_ms: u32,
}

/// [`NativeTracer::dump`]'s file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum TraceFormat {
    Log = 0,
    JsonLines = 1,
}

type Ctx = *mut c_void;

/// The C table (`vise_native_tracer_api_v1`).
#[repr(C)]
#[derive(Clone, Copy)]
struct Api {
    size: u32,
    version: u32,
    ctx: Ctx,
    is_enabled: Option<unsafe extern "C" fn(Ctx) -> u32>,
    set_enabled: Option<unsafe extern "C" fn(Ctx, u32)>,
    set_flags: Option<unsafe extern "C" fn(Ctx, u32, u32, u32, u32)>,
    add_allow: Option<unsafe extern "C" fn(Ctx, u64) -> crate::sys::vise_status_t>,
    add_block: Option<unsafe extern "C" fn(Ctx, u64) -> crate::sys::vise_status_t>,
    clear_filters: Option<unsafe extern "C" fn(Ctx)>,
    clear_records: Option<unsafe extern "C" fn(Ctx)>,
    stats: Option<unsafe extern "C" fn(Ctx, *mut raw::Stats)>,
    snapshot_recent: Option<unsafe extern "C" fn(Ctx, *mut raw::Event, u32) -> u32>,
    snapshot_summary: Option<unsafe extern "C" fn(Ctx, *mut raw::Summary, u32) -> u32>,
    dump_to_file:
        Option<unsafe extern "C" fn(Ctx, *const c_char, u32) -> crate::sys::vise_status_t>,
    record_event: Option<unsafe extern "C" fn(Ctx, *const raw::Event)>,
}

// The C header's layout on 64-bit targets.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<raw::Summary>() == 160);
    assert!(size_of::<raw::Stats>() == 40);
    assert!(size_of::<raw::Event>() == 176);
    assert!(size_of::<Api>() == 16 + 12 * 8);
};

/// The functions every call below uses, checked present.
#[derive(Clone, Copy)]
struct Functions {
    ctx: Ctx,
    is_enabled: unsafe extern "C" fn(Ctx) -> u32,
    set_enabled: unsafe extern "C" fn(Ctx, u32),
    set_flags: unsafe extern "C" fn(Ctx, u32, u32, u32, u32),
    add_allow: unsafe extern "C" fn(Ctx, u64) -> crate::sys::vise_status_t,
    add_block: unsafe extern "C" fn(Ctx, u64) -> crate::sys::vise_status_t,
    clear_filters: unsafe extern "C" fn(Ctx),
    clear_records: unsafe extern "C" fn(Ctx),
    stats: unsafe extern "C" fn(Ctx, *mut raw::Stats),
    snapshot_recent: unsafe extern "C" fn(Ctx, *mut raw::Event, u32) -> u32,
    snapshot_summary: unsafe extern "C" fn(Ctx, *mut raw::Summary, u32) -> u32,
    dump_to_file: unsafe extern "C" fn(Ctx, *const c_char, u32) -> crate::sys::vise_status_t,
}

/// VISE's native tracer.
pub struct NativeTracer(Functions);

impl std::fmt::Debug for NativeTracer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeTracer")
            .field("ctx", &self.0.ctx)
            .finish_non_exhaustive()
    }
}

// SAFETY: the bridge is VISE's process-wide tracer; every function takes
// the tracer's own lock (VISE's `core/src/native_tracer.cpp`), so it may be
// called from any thread, at the same time.
unsafe impl Send for NativeTracer {}
// SAFETY: as above.
unsafe impl Sync for NativeTracer {}

/// At most `max` rows from one of the bridge's snapshot functions.
///
/// # Safety
/// `Row` must be the row type of `snapshot`, plain integers and C chars, and
/// `ctx` from the same table.
unsafe fn snapshot<Row: Copy, T: for<'a> From<&'a Row>>(
    snapshot: unsafe extern "C" fn(Ctx, *mut Row, u32) -> u32,
    ctx: Ctx,
    max: usize,
) -> Vec<T> {
    let room = u32::try_from(max).unwrap_or(u32::MAX);
    // SAFETY: all-zero is a valid row, per this function's contract.
    let mut rows = vec![unsafe { std::mem::zeroed::<Row>() }; room as usize];
    // SAFETY: the function and context are the caller's contract; `rows` has
    // room for `room` rows.
    let count = unsafe { snapshot(ctx, rows.as_mut_ptr(), room) };
    rows.iter().take(count as usize).map(T::from).collect()
}

impl NativeTracer {
    /// Finds the tracer `vise_core.dll` exports. Fails off Windows, without
    /// VISE's core, or if the bridge is another version.
    pub fn find() -> Result<Self> {
        let get = bridge_entry()?;
        // SAFETY: all-zero is a valid `Api` (null pointer, no functions).
        let mut api: Api = unsafe { std::mem::zeroed() };
        // SAFETY: the export fills at most `size` bytes of `api`.
        let ok = unsafe { get(std::ptr::from_mut(&mut api).cast(), size_of::<Api>() as u32) };
        if ok == 0 || api.version != API_VERSION || (api.size as usize) < size_of::<Api>() {
            return Err(Error::msg(format!(
                "VISE's native tracer bridge refused (ok={ok}, version={}, size={})",
                api.version, api.size
            )));
        }
        let missing = || Error::msg("VISE's native tracer bridge is missing functions");
        Ok(Self(Functions {
            ctx: api.ctx,
            is_enabled: api.is_enabled.ok_or_else(missing)?,
            set_enabled: api.set_enabled.ok_or_else(missing)?,
            set_flags: api.set_flags.ok_or_else(missing)?,
            add_allow: api.add_allow.ok_or_else(missing)?,
            add_block: api.add_block.ok_or_else(missing)?,
            clear_filters: api.clear_filters.ok_or_else(missing)?,
            clear_records: api.clear_records.ok_or_else(missing)?,
            stats: api.stats.ok_or_else(missing)?,
            snapshot_recent: api.snapshot_recent.ok_or_else(missing)?,
            snapshot_summary: api.snapshot_summary.ok_or_else(missing)?,
            dump_to_file: api.dump_to_file.ok_or_else(missing)?,
        }))
    }

    /// Whether it is recording.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        // SAFETY: a function and the context from the same bridge table.
        unsafe { (self.0.is_enabled)(self.0.ctx) != 0 }
    }

    /// Starts or stops recording.
    pub fn set_enabled(&self, enabled: bool) {
        // SAFETY: as above.
        unsafe { (self.0.set_enabled)(self.0.ctx, u32::from(enabled)) }
    }

    /// What to record.
    pub fn set_flags(&self, flags: TraceFlags) {
        // SAFETY: as above.
        unsafe {
            (self.0.set_flags)(
                self.0.ctx,
                u32::from(flags.unnamed_only),
                u32::from(flags.game),
                u32::from(flags.mods),
                flags.deduplicate_ms,
            )
        }
    }

    /// Records only these natives from now on (with [`allow`](Self::allow)
    /// calls before it), a [`Native`](crate::Native) or its [`NativeHash`].
    pub fn allow(&self, native: impl Into<NativeHash>) -> Result<()> {
        // SAFETY: as above.
        Error::check(unsafe { (self.0.add_allow)(self.0.ctx, native.into().0) })
    }

    /// Never records this native.
    pub fn block(&self, native: impl Into<NativeHash>) -> Result<()> {
        // SAFETY: as above.
        Error::check(unsafe { (self.0.add_block)(self.0.ctx, native.into().0) })
    }

    /// Forgets every [`allow`](Self::allow) and [`block`](Self::block).
    pub fn clear_filters(&self) {
        // SAFETY: as above.
        unsafe { (self.0.clear_filters)(self.0.ctx) }
    }

    /// Forgets the calls recorded so far.
    pub fn clear_records(&self) {
        // SAFETY: as above.
        unsafe { (self.0.clear_records)(self.0.ctx) }
    }

    #[must_use]
    pub fn stats(&self) -> TraceStats {
        // SAFETY: all-zero is valid: plain integers.
        let mut stats: raw::Stats = unsafe { std::mem::zeroed() };
        // SAFETY: as above; `stats` is a valid out-pointer.
        unsafe { (self.0.stats)(self.0.ctx, &mut stats) };
        stats.into()
    }

    /// The most recent calls, oldest first, at most `max` (the ring keeps
    /// 4,096 by default).
    #[must_use]
    pub fn recent(&self, max: usize) -> Vec<TracedCall> {
        // SAFETY: a function and the context from the same bridge table, and
        // its row type.
        unsafe { snapshot(self.0.snapshot_recent, self.0.ctx, max) }
    }

    /// One row per native called since the last clear, most-called first,
    /// at most `max`.
    #[must_use]
    pub fn summary(&self, max: usize) -> Vec<TraceSummary> {
        // SAFETY: as for `recent`.
        unsafe { snapshot(self.0.snapshot_summary, self.0.ctx, max) }
    }

    /// Writes the retained calls to `path` (UTF-8).
    pub fn dump(&self, path: &std::path::Path, format: TraceFormat) -> Result<()> {
        let path = path
            .to_str()
            .ok_or_else(|| Error::msg("trace path is not UTF-8"))?;
        let path = std::ffi::CString::new(path).map_err(Error::msg)?;
        // SAFETY: as above; `path` is NUL-terminated and outlives the call.
        Error::check(unsafe { (self.0.dump_to_file)(self.0.ctx, path.as_ptr(), format as u32) })
    }
}

type BridgeFn = unsafe extern "C" fn(*mut c_void, u32) -> i32;

#[cfg(windows)]
fn bridge_entry() -> Result<BridgeFn> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let module: Vec<u16> = "vise_core.dll".encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated wide string; looks up an already-loaded module.
    let handle = unsafe { GetModuleHandleW(module.as_ptr()) };
    if handle.is_null() {
        return Err(Error::msg("vise_core.dll is not loaded"));
    }
    // SAFETY: a NUL-terminated name; `handle` is a loaded module.
    let proc = unsafe {
        GetProcAddress(
            handle,
            c"vise_core_get_native_tracer_bridge".as_ptr().cast(),
        )
    };
    let proc = proc.ok_or_else(|| Error::msg("this VISE has no native tracer bridge"))?;
    // SAFETY: the export has this signature (`native_tracer.hpp`).
    Ok(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, BridgeFn>(proc) })
}

#[cfg(not(windows))]
fn bridge_entry() -> Result<BridgeFn> {
    Err(Error::msg("VISE's native tracer is only on Windows"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes one call of `VEHICLE::FOO` with five arguments, then an unnamed
    /// native's with one.
    unsafe extern "C" fn two_rows(_: Ctx, out: *mut raw::Summary, room: u32) -> u32 {
        assert!(room >= 2);
        // SAFETY: the caller has room for `room` rows.
        let rows = unsafe { std::slice::from_raw_parts_mut(out, 2) };
        rows[0].hash = 0x1234;
        rows[0].hit_count = 7;
        rows[0].arg_count = 5;
        rows[0].last_args = [1, 2, 3, 4];
        rows[0].last_result = 9;
        for (to, from) in rows[0].name.iter_mut().zip(b"VEHICLE::FOO") {
            *to = *from as c_char;
        }
        rows[1].arg_count = 1;
        rows[1].is_unnamed = 1;
        rows[1].last_args[0] = 0xA;
        2
    }

    #[test]
    fn rows_become_plain_values() {
        // SAFETY: `two_rows` writes `raw::Summary` rows and ignores `ctx`.
        let rows: Vec<TraceSummary> = unsafe { snapshot(two_rows, std::ptr::null_mut(), 10) };
        assert_eq!(
            rows,
            [
                TraceSummary {
                    hash: NativeHash(0x1234),
                    hit_count: 7,
                    arg_count: 5,
                    last_args: vec![1, 2, 3, 4],
                    last_result: 9,
                    name: Some("VEHICLE::FOO".into()),
                },
                TraceSummary {
                    hash: NativeHash(0),
                    hit_count: 0,
                    arg_count: 1,
                    last_args: vec![0xA],
                    last_result: 0,
                    name: None,
                },
            ]
        );
    }

    #[test]
    fn events_name_their_source() {
        // SAFETY: plain integers and C chars.
        let mut row: raw::Event = unsafe { std::mem::zeroed() };
        for (source, named) in [
            (1, TraceSource::GameScript),
            (2, TraceSource::ViseMod),
            (3, TraceSource::Unknown(3)),
        ] {
            row.source = source;
            assert_eq!(TracedCall::from(&row).source, named);
        }
    }

    #[test]
    fn bridge_is_absent_off_windows() {
        #[cfg(not(windows))]
        assert!(NativeTracer::find().is_err());
    }
}
