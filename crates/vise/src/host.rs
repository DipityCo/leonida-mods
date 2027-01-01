//! The host table VISE passes a plugin, and the calls every plugin makes on
//! it: logging, capabilities, whether a menu is open.

use crate::{Error, Result, sys};
use std::fmt::Display;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

/// Severity for [`Host::log`].
///
/// VISE drops lines below `log_level` in the `[vise]` section of `vise.ini`
/// (`trace`, `debug`, `info`, `warn` or `error`; `info` if not set). That goes
/// for every plugin, is read once when the game starts, and cannot be asked
/// for by a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(i32)]
pub enum LogLevel {
    Trace = sys::VISE_LOG_TRACE,
    Debug = sys::VISE_LOG_DEBUG,
    Info = sys::VISE_LOG_INFO,
    Warn = sys::VISE_LOG_WARN,
    Error = sys::VISE_LOG_ERROR,
}

/// A host capability, for [`Host::has_capability`]. Any `&str` works too,
/// for names this enum does not list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// [`NativeInvoker::call`](crate::NativeInvoker::call) and the rest of
    /// [`NativeInvoker`](crate::NativeInvoker).
    Natives,
    /// [`Host::hook`] and [`Host::register_hook`].
    Hooks,
    /// [`KeyboardPlugin`](crate::KeyboardPlugin).
    Keyboard,
    /// [`HudPlugin`](crate::HudPlugin).
    OverlayDraw,
    /// [`Host::subscribe`].
    Events,
    PauseMenu,
    Fibers,
    LogRead,
}

impl Capability {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Natives => "natives",
            Self::Hooks => "hooks",
            Self::Keyboard => "keyboard",
            Self::OverlayDraw => "overlay_draw",
            Self::Events => "events",
            Self::PauseMenu => "pause_menu",
            Self::Fibers => "fibers",
            Self::LogRead => "log_read",
        }
    }
}

impl AsRef<str> for Capability {
    fn as_ref(&self) -> &str {
        self.name()
    }
}

/// A plugin's place for the host table, in its `'static`
/// [`Slot`](crate::__private::Slot). Every [`Host`] goes through it, so once
/// it is closed none of them can reach a table VISE may have freed.
#[derive(Debug)]
pub(crate) struct HostSlot {
    name: &'static str,
    /// Null unless the plugin is loaded.
    table: AtomicPtr<sys::vise_host_api_v1>,
    /// Calls using the table right now.
    users: AtomicUsize,
    /// The plugin's callbacks and [`NativeHook`](crate::NativeHook)s are not to
    /// run any more.
    stopped: AtomicBool,
}

impl HostSlot {
    pub(crate) const fn new(name: &'static str) -> Self {
        Self {
            name,
            table: AtomicPtr::new(std::ptr::null_mut()),
            users: AtomicUsize::new(0),
            stopped: AtomicBool::new(false),
        }
    }

    /// Gives every [`Host`] of this slot `table`.
    ///
    /// # Safety
    /// `table` must have passed [`sys::vise_host_compatible`] and stay valid
    /// until [`close`](Self::close) returns.
    pub(crate) unsafe fn open(&'static self, table: NonNull<sys::vise_host_api_v1>) -> Host {
        self.table.store(table.as_ptr(), Ordering::SeqCst);
        self.stopped.store(false, Ordering::SeqCst);
        Host { slot: self }
    }

    /// Takes the table away again: from now on every [`Host`] call fails, and
    /// hooks only forward. Waits for calls other threads are in the middle of.
    pub(crate) fn close(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        // SeqCst here and in `HostSlot::with`: a call either sees the null, or
        // is counted by the time this looks.
        self.table.store(std::ptr::null_mut(), Ordering::SeqCst);
        while self.users.load(Ordering::SeqCst) != 0 {
            std::thread::yield_now();
        }
    }

    pub(crate) fn has_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    /// Whether this slot is open with `table`.
    pub(crate) fn holds(&self, table: *const sys::vise_host_api_v1) -> bool {
        !table.is_null() && std::ptr::eq(self.table.load(Ordering::SeqCst), table)
    }

    fn with<R>(&self, f: impl FnOnce(&sys::vise_host_api_v1) -> R) -> Result<R> {
        struct User<'a>(&'a AtomicUsize);
        impl Drop for User<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        self.users.fetch_add(1, Ordering::SeqCst);
        let _user = User(&self.users);
        // SAFETY: null, or a table that stays valid until `close` returns
        // (`open`'s contract), which waits for this call.
        match unsafe { self.table.load(Ordering::SeqCst).as_ref() } {
            Some(table) => Ok(f(table)),
            None => Err(Error::Unavailable),
        }
    }
}

/// VISE, as this plugin reaches it. Every log line starts with the plugin's
/// name.
///
/// Copy it wherever it is needed, a `static` for a detour included. It works
/// from [`Plugin::init`](crate::Plugin::init) until the plugin has been shut
/// down and dropped; after that logging does nothing and every other call
/// fails with [`Error::Unavailable`].
#[derive(Debug, Clone, Copy)]
pub struct Host {
    slot: &'static HostSlot,
}

impl Host {
    /// Runs `f` on the raw table, for parts of the ABI this crate does not
    /// wrap yet. Shutting the plugin down waits for `f`, so do not keep it
    /// waiting on another thread.
    pub fn with_raw<R>(&self, f: impl FnOnce(&sys::vise_host_api_v1) -> R) -> Result<R> {
        self.slot.with(f)
    }

    /// As [`with_raw`](Self::with_raw), for an `f` that can itself fail.
    pub(crate) fn try_with_raw<R>(
        &self,
        f: impl FnOnce(&sys::vise_host_api_v1) -> Result<R>,
    ) -> Result<R> {
        self.slot.with(f)?
    }

    /// Stops the plugin, see [`Plugin`](crate::Plugin), and logs why.
    pub(crate) fn stop(&self, why: impl Display) {
        self.log(LogLevel::Error, format_args!("stopped: {why}"));
        self.slot.stopped.store(true, Ordering::SeqCst);
    }

    pub(crate) fn has_stopped(&self) -> bool {
        self.slot.has_stopped()
    }

    /// The plugin's name ([`PluginInfo::name`](crate::PluginInfo::name)).
    #[must_use]
    pub fn plugin_name(&self) -> &'static str {
        self.slot.name
    }

    /// Writes one line to `vise.log`, as `"<plugin name>: <message>"`. The
    /// message is a string or, for one with values in it, `format_args!`.
    ///
    /// With the `log` feature, the [`log`](https://docs.rs/log) crate's macros
    /// do the same from anywhere in the plugin, without a `Host`.
    ///
    /// Works on any thread, [`HudPlugin::hud`](crate::HudPlugin::hud) and detours
    /// included: VISE 1.1.0's logger takes its own locks and writes the file on
    /// its own thread (its docs do not promise that). It does wait for an
    /// [`Error`](LogLevel::Error) line to be on disk, up to 250 ms, so keep
    /// those rare where the game waits for you.
    pub fn log(&self, level: LogLevel, message: impl Display) {
        let line = format!("{}: {message}", self.plugin_name());
        // A plugin that has been shut down has nowhere to log to.
        let _ = self.with_raw(|api| {
            if let Some(log) = api.log {
                // SAFETY: `ctx` comes from the same table; the view borrows
                // `line`, which outlives the call.
                unsafe { log(api.ctx, level as i32, sys::vise_str_view_t::from_str(&line)) }
            }
        });
    }

    /// Whether the host provides a capability: a [`Capability`], or any
    /// name as a string. Unknown names report `false`.
    #[must_use]
    pub fn has_capability(&self, capability: impl AsRef<str>) -> bool {
        let present = self.try_with_raw(|api| {
            let query = api.query_capability.ok_or(Error::NotSupported)?;
            let mut present = 0;
            // SAFETY: `ctx` comes from the same table, the view borrows the
            // name, and `present` is a valid out-pointer.
            Error::check(unsafe {
                query(
                    api.ctx,
                    sys::vise_str_view_t::from_str(capability.as_ref()),
                    &mut present,
                )
            })?;
            Ok(present != 0)
        });
        present.unwrap_or(false)
    }

    /// Whether a VISE menu or other VISE UI is open and capturing input
    /// (hotkeys should usually be ignored then).
    pub fn is_menu_open(&self) -> Result<bool> {
        self.try_with_raw(|api| {
            let is_menu_open = api.is_menu_open.ok_or(Error::NotSupported)?;
            let mut open = 0;
            // SAFETY: `ctx` comes from the same table; `open` is a valid
            // out-pointer.
            Error::check(unsafe { is_menu_open(api.ctx, &mut open) })?;
            Ok(open != 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn empty_table() -> sys::vise_host_api_v1 {
        // SAFETY: every field is a nullable pointer or integer.
        let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        api.size = size_of::<sys::vise_host_api_v1>() as u32;
        api
    }

    #[test]
    fn a_closed_host_fails_instead_of_reaching_the_table() {
        static SLOT: HostSlot = HostSlot::new("Test");
        let api = Box::new(empty_table());
        // SAFETY: `api` is dropped only after `close`.
        let host = unsafe { SLOT.open(NonNull::from(&*api)) };
        assert!(SLOT.holds(&*api));
        assert_eq!(host.with_raw(|api| api.size), Ok(api.size));
        assert_eq!(host.is_menu_open(), Err(Error::NotSupported));
        SLOT.close();
        assert!(!SLOT.holds(&*api));
        drop(api);
        assert_eq!(host.with_raw(|api| api.size), Err(Error::Unavailable));
        assert_eq!(host.is_menu_open(), Err(Error::Unavailable));
        assert!(!host.has_capability(Capability::Natives));
        host.log(LogLevel::Info, "goes nowhere");
        assert_eq!(host.plugin_name(), "Test");
    }

    #[test]
    fn closing_waits_for_calls_in_progress() {
        static SLOT: HostSlot = HostSlot::new("Test");
        let api: &'static _ = Box::leak(Box::new(empty_table()));
        // SAFETY: `api` is never freed.
        let host = unsafe { SLOT.open(NonNull::from(api)) };
        let (entered, wait_entered) = mpsc::channel();
        let (closed, wait_closed) = mpsc::channel();
        let call = std::thread::spawn(move || {
            host.with_raw(|_| {
                entered.send(()).unwrap();
                // Nothing may close while this runs.
                wait_closed.recv_timeout(Duration::from_millis(50)).is_err()
            })
        });
        wait_entered.recv().unwrap();
        SLOT.close();
        // The call may have ended already, and its receiver with it.
        let _ = closed.send(());
        assert_eq!(call.join().unwrap(), Ok(true));
    }

    #[test]
    fn a_panic_in_a_raw_call_does_not_block_closing() {
        static SLOT: HostSlot = HostSlot::new("Test");
        let api: &'static _ = Box::leak(Box::new(empty_table()));
        // SAFETY: `api` is never freed.
        let host = unsafe { SLOT.open(NonNull::from(api)) };
        let panicked = std::panic::catch_unwind(|| host.with_raw(|_| panic!("in a raw call")));
        assert!(panicked.is_err());
        SLOT.close();
    }
}
