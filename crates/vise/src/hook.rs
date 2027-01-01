//! Game function hooks (ABI 1.6) and the game's executable (ABI 1.2).
//!
//! VISE overwrites the start of a game function with a jump to the plugin's
//! detour and hands back a pointer that runs the original. For a native's
//! handler, use the typed layer in [`native_hook!`](crate::native_hook) and
//! [`Host::hook`]; [`Host::register_hook`] is for any other function.
//!
//! A detour runs on whatever thread the game calls the function from,
//! outside VISE's fault guard, and may be called after the hook is removed.
//! See VISE's `docs/hooks.md`. Native-handler detours run on the script
//! thread that called the native, so they may call the handler they hook.
//! VISE removes a plugin's hooks itself when it unloads the plugin, before
//! `shutdown` runs; plugins need not unregister them. Until then a detour keeps
//! running, even if the plugin has stopped ([`Plugin`](crate::Plugin)).
//!
//! VISE 1.1.0 has hooks on Windows (and so under Wine and Proton) only: its
//! native Linux build has no [`Capability::Hooks`](crate::Capability::Hooks),
//! and registering one there fails with [`Error::NotSupported`].

use crate::{Error, Host, Result, memory, sys};
use std::ffi::c_void;

/// The game's executable, as VISE matched it and as it is loaded in this process
/// ([`Host::game_executable`]). VISE's documentation calls it the target image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameExecutable {
    base: u64,
    size: u64,
    build: String,
    coff_timestamp: u32,
}

impl GameExecutable {
    fn of(api: &sys::vise_host_api_v1) -> Result<Self> {
        let target_image = api.target_image.ok_or(Error::NotSupported)?;
        let mut info = sys::vise_target_image_info_v1 {
            size: size_of::<sys::vise_target_image_info_v1>() as u32,
            coff_timestamp: 0,
            base_address: 0,
            image_size: 0,
            build: sys::vise_str_view_t::EMPTY,
        };
        // SAFETY: `ctx` comes from the same table; `info` is a size-tagged
        // out-buffer.
        Error::check(unsafe { target_image(api.ctx, &mut info) })?;
        let build = if info.build.data.is_null() {
            String::new()
        } else {
            // SAFETY: VISE documents the view as valid for the host session,
            // which this call is in.
            String::from_utf8_lossy(unsafe { info.build.as_bytes() }).into_owned()
        };
        Ok(Self {
            base: info.base_address,
            size: info.image_size,
            build,
            coff_timestamp: info.coff_timestamp,
        })
    }

    /// Where it is loaded in this process.
    #[must_use]
    pub fn base(&self) -> u64 {
        self.base
    }

    /// Its size in bytes, as loaded.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The build VISE matched, e.g. `1.0.2.1`.
    #[must_use]
    pub fn build(&self) -> &str {
        &self.build
    }

    /// The image's COFF timestamp: tells apart two executables that report
    /// the same build string.
    #[must_use]
    pub fn coff_timestamp(&self) -> u32 {
        self.coff_timestamp
    }

    /// `Ok` if VISE matched `build`, otherwise an error naming both.
    pub fn require_build(&self, build: &str) -> Result<()> {
        if self.build == build {
            Ok(())
        } else {
            Err(Error::msg(format!(
                "game build is '{}', this plugin is for {build}",
                self.build
            )))
        }
    }

    /// Copies `len` bytes at `rva`, if they lie inside it and are
    /// readable. Meant for code: data the game is writing at that moment may
    /// come out half old, half new.
    #[must_use]
    pub fn read(&self, rva: u64, len: usize) -> Option<Vec<u8>> {
        if rva.checked_add(len as u64)? > self.size {
            return None;
        }
        // SAFETY: inside the executable (only `Host::game_executable` makes
        // one of these), which stays mapped for the life of the process.
        unsafe { memory::read_bytes(self.base.checked_add(rva)?, len) }
    }
}

/// A registered hook. VISE removes it when it unloads the plugin; pass it to
/// [`Host::unregister_hook`] to remove it sooner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HookHandle(sys::vise_handle_t);

impl Host {
    /// The game's executable, as VISE matched it.
    pub fn game_executable(&self) -> Result<GameExecutable> {
        self.try_with_raw(GameExecutable::of)
    }

    /// Puts `detour` in front of the game function at `rva` (relative to the
    /// executable's base). VISE writes a pointer that runs the original function to
    /// `*original` before the hook goes live. If `expected` is not empty
    /// (at most 32 bytes), registration fails with [`Error::NotFound`]
    /// unless the function starts with those bytes, which guards against a
    /// different game build.
    ///
    /// Needs [`Capability::Hooks`](crate::Capability::Hooks).
    ///
    /// # Safety
    /// `detour` must be a function with exactly the target's signature and
    /// calling convention, which in the game's code is Windows'
    /// (`extern "win64"`) on every system, and `original` must point at storage
    /// of the same function pointer type that lives as long as any call through
    /// the hook (in practice, a `static`). The detour must follow VISE's rules
    /// above and must not unwind.
    pub unsafe fn register_hook(
        &self,
        rva: u64,
        detour: *mut c_void,
        original: *mut *mut c_void,
        expected: &[u8],
    ) -> Result<HookHandle> {
        if expected.len() > sys::VISE_HOOK_MAX_EXPECTED_BYTES as usize {
            return Err(Error::InvalidArg);
        }
        let desc = sys::vise_hook_desc_v1 {
            size: size_of::<sys::vise_hook_desc_v1>() as u32,
            flags: 0,
            target_rva: rva,
            detour,
            original,
            expected: if expected.is_empty() {
                std::ptr::null()
            } else {
                expected.as_ptr()
            },
            expected_len: expected.len() as u32,
            reserved: 0,
        };
        self.try_with_raw(|api| {
            let register = api.register_hook.ok_or(Error::NotSupported)?;
            let mut handle = sys::vise_handle_t::default();
            // SAFETY: `ctx` comes from the same table; `desc` and `expected`
            // live for the call; the detour/original contract is the caller's.
            Error::check(unsafe { register(api.ctx, &desc, &mut handle) })?;
            Ok(HookHandle(handle))
        })
    }

    /// Removes a hook this plugin registered. On [`Error::Unavailable`] the
    /// hook is still in place and `handle` still valid; try again later.
    pub fn unregister_hook(&self, handle: HookHandle) -> Result<()> {
        self.try_with_raw(|api| {
            let unregister = api.unregister_hook.ok_or(Error::NotSupported)?;
            // SAFETY: `ctx` comes from the same table; VISE validates the
            // handle.
            Error::check(unsafe { unregister(api.ctx, handle.0) })
        })
    }
}
