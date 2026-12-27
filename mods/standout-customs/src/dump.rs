//! Saves the game's own tables of vehicle parts and presets, and the standouts
//! file they give, to `standout-customs/dump/` in the game's folder.
//!
//! It only reads memory: no hooks, no natives, nothing in the game is changed.
//! It has a thread of its own, because the game ends itself when it is held up
//! for 30 seconds.

mod standouts;
mod tables;

use crate::{catalog, standouts_file};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;
use vise::Host;

/// The build whose addresses `tables` knows, and its executable's timestamp.
const BUILD: &str = "1.0.2.1";
const TIMESTAMP: u32 = 0x6af7_83d4;

/// Set when the plugin stops: every read then fails, which ends the work.
static STOPPING: AtomicBool = AtomicBool::new(false);

/// What was saved, or why nothing was.
pub type Outcome = Result<String, String>;

#[derive(Debug, Default)]
pub struct Dump {
    saving: Option<JoinHandle<Outcome>>,
}

impl Dump {
    /// Starts a dump, unless one is running or this is not the build `tables`
    /// knows.
    pub fn start(&mut self, host: Host) -> Outcome {
        if self.saving.is_some() {
            return Err("one is running already".into());
        }
        let game = host.game_executable().map_err(|err| err.to_string())?;
        game.require_build(BUILD).map_err(|err| err.to_string())?;
        if game.coff_timestamp() != TIMESTAMP {
            return Err(format!(
                "this {BUILD} executable is another one (timestamp {:#x})",
                game.coff_timestamp()
            ));
        }
        let base = game.base();
        STOPPING.store(false, Ordering::Relaxed);
        let thread = std::thread::Builder::new().name("standouts-dump".into());
        let saving = thread.spawn(move || save(base));
        self.saving = Some(saving.map_err(|err| err.to_string())?);
        Ok("reading the game's tables, keep playing".into())
    }

    /// How the dump went, once it is done.
    pub fn finished(&mut self) -> Option<Outcome> {
        let done = self.saving.take_if(|saving| saving.is_finished())?;
        let outcome = done.join();
        Some(outcome.unwrap_or_else(|_| Err("it panicked".into())))
    }

    /// Ends the dump and waits for its thread, whose code is gone once the
    /// plugin is unloaded.
    pub fn stop(&mut self) {
        STOPPING.store(true, Ordering::Relaxed);
        if let Some(saving) = self.saving.take() {
            let _ = saving.join();
        }
    }
}

/// `base`: where the game's executable is loaded.
fn save(base: u64) -> Outcome {
    let started = Instant::now();
    let (tables, summary) = tables::read(&copy, base)?;
    if STOPPING.load(Ordering::Relaxed) {
        return Err("the plugin was stopped".into());
    }
    let dir = standouts_file::dir().join("dump");
    write(&dir, "tables.txt", &tables.to_text())?;

    let (list, notes) = standouts::list(&tables, catalog::standouts());
    for note in notes {
        log::info!("dump: {note}");
    }
    write(&dir, "standouts.toml", &standouts::to_file(&list))?;
    Ok(format!(
        "{} standouts saved to {}\nfrom {}, in {:.1} s",
        list.len(),
        dir.join("standouts.toml").display(),
        summary,
        started.elapsed().as_secs_f32()
    ))
}

fn write(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    let path = dir.join(name);
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(&path, text))
        .map_err(|err| format!("{}: {err}", path.display()))
}

/// Copies `len` bytes at `address`, or `None` if they are not all readable.
///
/// Windows does the copy and fails it if the memory is not there, even if the
/// game frees it meanwhile. Asking first (`vise::memory`) costs more the larger
/// the block of memory is, which is too slow for whole tables.
#[cfg(windows)]
fn copy(address: u64, len: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    if STOPPING.load(Ordering::Relaxed) {
        return None;
    }
    let mut bytes = vec![0u8; len];
    let mut copied = 0;
    // SAFETY: `bytes` has room for `len` bytes and `copied` is a valid
    // out-pointer; `address` may be anything.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            bytes.as_mut_ptr().cast(),
            len,
            &mut copied,
        )
    };
    (ok != 0 && copied == len).then_some(bytes)
}

/// The game runs on Windows only.
#[cfg(not(windows))]
fn copy(_address: u64, _len: usize) -> Option<Vec<u8>> {
    None
}
