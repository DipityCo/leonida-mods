use crate::host::HostSlot;
use crate::hud::{self, Cmd, Hud};
use crate::{Capability, Error, Host, Key, KeyEvent, LogLevel, NativeInvoker, Result, sys};
use std::any::Any;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::{Mutex, MutexGuard, TryLockError};

/// Name, version and author reported to VISE.
#[derive(Debug, Clone, Copy)]
pub struct PluginInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub author: &'static str,
}

impl PluginInfo {
    #[must_use]
    pub const fn new(name: &'static str, version: &'static str, author: &'static str) -> Self {
        Self {
            name,
            version,
            author,
        }
    }
}

/// A VISE plugin. Register the type with [`plugin!`](crate::plugin!).
///
/// The value returned by `init` lives until VISE shuts the plugin down.
/// `tick` runs on the game's script thread, the only place natives can be
/// called: it gets the [`NativeInvoker`] that calls them. Implement [`KeyboardPlugin`]
/// to get key presses and [`HudPlugin`] to draw on the screen. Every callback is
/// panic-guarded: a panic is logged and the plugin keeps running. The same panic
/// again is logged ever more rarely (the 2nd, 4th, 8th time and so on), so one
/// in every tick does not flood the log.
pub trait Plugin: Sized + Send + 'static {
    const INFO: PluginInfo;

    /// Called once when VISE loads the plugin. Returning an error unloads it.
    fn init(host: Host) -> Result<Self>;

    /// Called every script tick. `natives` calls natives, until this returns;
    /// `dt_seconds` is the time since the last tick.
    ///
    /// Returning an error stops the plugin: the error is logged, and of its
    /// callbacks only [`shutdown`](Self::shutdown) is called again. Its hooks
    /// keep running.
    fn tick(&mut self, natives: NativeInvoker<'_>, dt_seconds: f64) -> Result<()> {
        let _ = (natives, dt_seconds);
        Ok(())
    }

    /// Called once before the plugin is unloaded. The plugin is dropped after.
    fn shutdown(&mut self, host: Host) {
        let _ = host;
    }
}

/// A plugin that gets key presses, when the host has
/// [`Capability::Keyboard`]; without it, a warning is logged and the plugin
/// runs without keys. Implementing this is all it takes: [`plugin!`](crate::plugin!)
/// sees it.
///
/// With frame generation, VISE only has keys while some plugin draws, as a
/// [`HudPlugin`] does.
pub trait KeyboardPlugin: Plugin {
    /// Called for each key press and release in the game window, in order,
    /// on the window thread, or at the start of the next tick if the plugin
    /// was busy. Natives can't be called from here: note what you need and
    /// act on it in [`Plugin::tick`], as in [`NativeInvoker`]'s example.
    fn key(&mut self, host: Host, event: KeyEvent);
}

/// A plugin that draws on the screen, when the host has
/// [`Capability::OverlayDraw`]; without it, a warning is logged and the
/// plugin runs without. Implementing this is all it takes:
/// [`plugin!`](crate::plugin!) sees it.
pub trait HudPlugin: Plugin {
    /// Draws this frame, on the overlay render thread, which waits while it
    /// runs: keep it cheap. While the plugin is busy in another callback, the
    /// last frame is shown again instead.
    fn hud(&mut self, hud: &mut Hud<'_>);
}

type KeyFn<T> = fn(&mut T, Host, KeyEvent);
type HudFn<T> = fn(&mut T, &mut Hud<'_>);

/// Which optional callbacks `T` has. `Callbacks::<T>::KEY` is
/// [`KeyboardPlugin::key`] if `T` has it: an inherent constant wins over a trait's,
/// but this one is only there for a `T: KeyboardPlugin`. For any other `T` the
/// name means [`NoKeyboard::KEY`], if that trait is in scope. That holds only
/// where `T` is a concrete type, so it is up to [`plugin!`](crate::plugin!).
#[derive(Debug)]
pub struct Callbacks<T>(std::marker::PhantomData<T>);

impl<T: KeyboardPlugin> Callbacks<T> {
    pub const KEY: Option<KeyFn<T>> = Some(T::key);
}

impl<T: HudPlugin> Callbacks<T> {
    pub const HUD: Option<HudFn<T>> = Some(T::hud);
}

/// See [`Callbacks`].
pub trait NoKeyboard<T> {
    const KEY: Option<KeyFn<T>> = None;
}

impl<T> NoKeyboard<T> for Callbacks<T> {}

/// See [`Callbacks`].
pub trait NoHud<T> {
    const HUD: Option<HudFn<T>> = None;
}

impl<T> NoHud<T> for Callbacks<T> {}

/// The [`Slot`] for a plugin type, with the callbacks it implements.
#[doc(hidden)]
#[macro_export]
macro_rules! __slot {
    ($ty:ty) => {{
        #[allow(unused_imports)] // each is used only if the plugin has no such callback
        use $crate::__private::{NoHud as _, NoKeyboard as _};
        $crate::__private::Slot::new(
            $crate::__private::Callbacks::<$ty>::KEY,
            $crate::__private::Callbacks::<$ty>::HUD,
        )
    }};
}

/// Exports `vise_plugin_init` and `vise_plugin_shutdown` for a [`Plugin`].
/// Use it exactly once, in a `cdylib` crate. VISE calls the plugin's
/// [`KeyboardPlugin`](crate::KeyboardPlugin) and
/// [`HudPlugin`](crate::HudPlugin) callbacks if it implements them.
#[macro_export]
macro_rules! plugin {
    ($ty:ty) => {
        const _: () = {
            static SLOT: $crate::__private::Slot<$ty> = $crate::__slot!($ty);

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn vise_plugin_init(
                host: *const $crate::sys::vise_host_api_v1,
                info: *mut $crate::sys::vise_plugin_info_v1,
            ) -> $crate::sys::vise_status_t {
                // SAFETY: called by the VISE host with its table and info out-pointer.
                unsafe { $crate::__private::init(&SLOT, host, info) }
            }

            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn vise_plugin_shutdown(
                host: *const $crate::sys::vise_host_api_v1,
            ) {
                // SAFETY: called by the VISE host with the table it passed to init.
                unsafe { $crate::__private::shutdown(&SLOT, host) }
            }
        };
    };
}

/// Per-plugin state behind the exported entry points.
#[derive(Debug)]
pub struct Slot<T> {
    key: Option<KeyFn<T>>,
    hud: Option<HudFn<T>>,
    host: HostSlot,
    state: Mutex<Option<State<T>>>,
    /// The last frame [`HudPlugin::hud`] drew, replayed while the plugin is busy.
    hud_cache: Mutex<Vec<Cmd>>,
    /// Key events that came while the plugin was busy, delivered before the
    /// next tick or key event. The window thread never waits on the plugin.
    pending_keys: Mutex<Vec<KeyEvent>>,
}

/// Key events held while the plugin is busy; more are dropped.
const MAX_PENDING_KEYS: usize = 64;

#[derive(Debug)]
struct State<T> {
    plugin: T,
    host: Host,
    tick: sys::vise_handle_t,
    key: sys::vise_handle_t,
    hud: sys::vise_handle_t,
    panics: PanicLog,
    /// [`Plugin::tick`] returned an error.
    stopped: bool,
}

/// Different panics told apart; any more are counted together.
const MAX_PANICS: usize = 16;

/// How often each panic of the callbacks VISE keeps calling has come.
#[derive(Debug, Default)]
struct PanicLog {
    seen: Vec<(String, u32)>,
    others: u32,
}

impl PanicLog {
    /// Logs `panic` the first time, then each time its count has doubled.
    fn log(&mut self, host: Host, during: &str, panic: &(dyn Any + Send)) {
        let line = panic_line(during, panic);
        match self.count(&line) {
            1 => host.log(LogLevel::Error, &line),
            n if n.is_power_of_two() => {
                host.log(LogLevel::Error, format_args!("{line} ({n} times so far)"))
            }
            _ => {}
        }
    }

    /// Counts one more `line`.
    fn count(&mut self, line: &str) -> u32 {
        let mut at = self.seen.iter().position(|(seen, _)| seen == line);
        if at.is_none() && self.seen.len() < MAX_PANICS {
            at = Some(self.seen.len());
            self.seen.push((line.to_owned(), 0));
        }
        let count = match at {
            Some(at) => &mut self.seen[at].1,
            None => &mut self.others,
        };
        *count = count.saturating_add(1);
        *count
    }
}

impl<T: Plugin> Slot<T> {
    #[must_use]
    pub const fn new(key: Option<KeyFn<T>>, hud: Option<HudFn<T>>) -> Self {
        Self {
            key,
            hud,
            host: HostSlot::new(T::INFO.name),
            state: Mutex::new(None),
            hud_cache: Mutex::new(Vec::new()),
            pending_keys: Mutex::new(Vec::new()),
        }
    }

    /// A panic inside a callback must not wedge the plugin for good.
    fn lock(&self) -> MutexGuard<'_, Option<State<T>>> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn hud_cache(&self) -> MutexGuard<'_, Vec<Cmd>> {
        self.hud_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn pending_keys(&self) -> MutexGuard<'_, Vec<KeyEvent>> {
        self.pending_keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Body of the exported `vise_plugin_init`.
///
/// # Safety
/// `host` and `info` must be null or the pointers VISE passes to
/// `vise_plugin_init`; a non-null `host` must stay valid until `shutdown`
/// returns, or until this does if it fails.
pub unsafe fn init<T: Plugin>(
    slot: &'static Slot<T>,
    host: *const sys::vise_host_api_v1,
    info: *mut sys::vise_plugin_info_v1,
) -> sys::vise_status_t {
    // SAFETY: `host` is null or the host's table, per this function's contract.
    if !unsafe { sys::vise_host_compatible(host) } {
        return sys::VISE_ERR_ABI_MISMATCH;
    }
    let (Some(table), Some(info)) = (NonNull::new(host.cast_mut()), NonNull::new(info)) else {
        return sys::VISE_ERR_INVALID_ARG;
    };
    if slot.lock().is_some() {
        return sys::VISE_ERR_ALREADY_REGISTERED;
    }
    // SAFETY: the table passed the compatibility check and is valid until
    // `shutdown` returns, or this does if it fails; both close the slot first.
    let host = unsafe { slot.host.open(table) };
    #[cfg(feature = "log")]
    crate::logger::install(host);
    if let Err(err) = start(slot, host) {
        slot.host.close();
        return err.status();
    }

    let PluginInfo {
        name,
        version,
        author,
    } = T::INFO;
    // SAFETY: VISE passes a writable info struct; the views are 'static.
    unsafe {
        info.write(sys::vise_plugin_info_v1 {
            size: size_of::<sys::vise_plugin_info_v1>() as u32,
            abi_major: sys::VISE_ABI_MAJOR,
            abi_minor: sys::VISE_ABI_MINOR,
            name: sys::vise_str_view_t::from_str(name),
            version: sys::vise_str_view_t::from_str(version),
            author: sys::vise_str_view_t::from_str(author),
        });
    }
    sys::VISE_OK
}

/// Makes the plugin and registers its callbacks. If this fails, nothing is
/// left behind.
fn start<T: Plugin>(slot: &'static Slot<T>, host: Host) -> Result<()> {
    if !host.with_raw(|api| api.register_tick.is_some() && api.unregister_tick.is_some())? {
        return Err(Error::NotSupported);
    }
    let plugin = match catch_unwind(|| T::init(host)) {
        Ok(Ok(plugin)) => plugin,
        Ok(Err(err)) => {
            host.log(LogLevel::Error, format_args!("init failed: {err}"));
            return Err(err);
        }
        Err(panic) => {
            log_panic(host, "init", &*panic);
            return Err(Error::Internal);
        }
    };

    // Store the plugin before registering so the first tick can find it.
    *slot.lock() = Some(State {
        plugin,
        host,
        tick: sys::vise_handle_t::default(),
        key: sys::vise_handle_t::default(),
        hud: sys::vise_handle_t::default(),
        panics: PanicLog::default(),
        stopped: false,
    });

    // What VISE passes each trampoline: `slot`, which is 'static, so it never
    // dangles.
    let user: *mut c_void = std::ptr::from_ref(slot).cast_mut().cast();
    let tick = register(host, |api, handle| {
        let register = api.register_tick?;
        // SAFETY: `ctx` is from the same table, `handle` a valid out-pointer,
        // and the trampoline matches `vise_tick_fn` and takes `user`.
        Some(unsafe { register(api.ctx, Some(tick_trampoline::<T>), user, handle) })
    });
    match tick {
        Ok(handle) => {
            if let Some(state) = slot.lock().as_mut() {
                state.tick = handle;
            }
        }
        Err(err) => {
            host.log(
                LogLevel::Error,
                format_args!("could not register tick: {err}"),
            );
            if let Some(mut state) = slot.lock().take() {
                run_shutdown(&mut state);
            }
            return Err(err);
        }
    }

    // Keys and the overlay are optional: a host without them still runs the
    // plugin.
    if slot.key.is_some() {
        let key = register_if(host, Capability::Keyboard, |api, handle| {
            let register = api.register_key?;
            // SAFETY: as for the tick; the trampoline matches `vise_key_fn`.
            Some(unsafe { register(api.ctx, Some(key_trampoline::<T>), user, handle) })
        });
        match key {
            Ok(handle) => {
                if let Some(state) = slot.lock().as_mut() {
                    state.key = handle;
                }
            }
            Err(err) => host.log(LogLevel::Warn, format_args!("no keyboard input: {err}")),
        }
    }
    if slot.hud.is_some() {
        let hud = register_if(host, Capability::OverlayDraw, |api, handle| {
            let register = api.register_hud?;
            // SAFETY: as for the tick; the trampoline matches `vise_hud_fn`.
            Some(unsafe { register(api.ctx, Some(hud_trampoline::<T>), user, handle) })
        });
        match hud {
            Ok(handle) => {
                if let Some(state) = slot.lock().as_mut() {
                    state.hud = handle;
                }
            }
            Err(err) => host.log(LogLevel::Warn, format_args!("no overlay: {err}")),
        }
    }
    Ok(())
}

/// The handle of a registration, which `call` makes with the table's own
/// function; `None` from it means the table has none.
fn register(
    host: Host,
    call: impl FnOnce(&sys::vise_host_api_v1, *mut sys::vise_handle_t) -> Option<sys::vise_status_t>,
) -> Result<sys::vise_handle_t> {
    let mut handle = sys::vise_handle_t::default();
    let status = host
        .with_raw(|api| call(api, &mut handle))?
        .ok_or(Error::NotSupported)?;
    Error::check(status)?;
    Ok(handle)
}

/// As [`register`], if the host has `capability`.
fn register_if(
    host: Host,
    capability: Capability,
    call: impl FnOnce(&sys::vise_host_api_v1, *mut sys::vise_handle_t) -> Option<sys::vise_status_t>,
) -> Result<sys::vise_handle_t> {
    if !host.has_capability(capability) {
        return Err(Error::NotSupported);
    }
    register(host, call)
}

/// Body of the exported `vise_plugin_shutdown`.
///
/// # Safety
/// `host` must be null or the pointer VISE passes to `vise_plugin_shutdown`.
pub unsafe fn shutdown<T: Plugin>(slot: &'static Slot<T>, host: *const sys::vise_host_api_v1) {
    if !slot.host.holds(host) {
        return;
    }
    // Take the state out first: a tick racing on another thread then sees
    // `None` instead of blocking unregister_tick on the lock.
    let Some(mut state) = slot.lock().take() else {
        return;
    };
    let host = state.host;
    let _ = host.with_raw(|api| {
        let registrations = [
            ("tick", state.tick, api.unregister_tick),
            ("key", state.key, api.unregister_key),
            ("hud", state.hud, api.unregister_hud),
        ];
        for (what, handle, unregister) in registrations {
            let (true, Some(unregister)) = (sys::vise_handle_valid(handle), unregister) else {
                continue;
            };
            // SAFETY: `ctx` is from the same table and the handle came from it.
            let status = unsafe { unregister(api.ctx, handle) };
            if let Err(err) = Error::check(status) {
                host.log(LogLevel::Warn, format_args!("unregister {what}: {err}"));
            }
        }
    });
    slot.hud_cache().clear();
    slot.pending_keys().clear();
    run_shutdown(&mut state);
    drop(state);
    // Last, as the plugin may have used its `Host` until it was dropped.
    slot.host.close();
}

fn run_shutdown<T: Plugin>(state: &mut State<T>) {
    let host = state.host;
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| state.plugin.shutdown(host))) {
        log_panic(host, "shutdown", &*panic);
    }
}

unsafe extern "C" fn tick_trampoline<T: Plugin>(user: *mut c_void, dt_seconds: f64) {
    // SAFETY: `user` is the `&'static Slot<T>` registered in `init`.
    let slot = unsafe { &*user.cast::<Slot<T>>() };
    let mut guard = slot.lock();
    let Some(state) = running(&mut guard) else {
        return;
    };
    deliver_pending_keys(slot, state);
    let host = state.host;
    // SAFETY: VISE calls this in its tick, on the script thread, and the
    // plugin can't keep the `NativeInvoker` beyond its own `tick`.
    let natives = unsafe { NativeInvoker::new_unchecked(host) };
    match catch_unwind(AssertUnwindSafe(|| state.plugin.tick(natives, dt_seconds))) {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            host.log(LogLevel::Error, format_args!("stopped: {err}"));
            state.stopped = true;
            slot.hud_cache().clear();
        }
        Err(panic) => state.panics.log(host, "tick", &*panic),
    }
}

/// The plugin, unless it has stopped or was shut down.
fn running<T>(state: &mut Option<State<T>>) -> Option<&mut State<T>> {
    state.as_mut().filter(|state| !state.stopped)
}

fn deliver_pending_keys<T: Plugin>(slot: &Slot<T>, state: &mut State<T>) {
    let pending = std::mem::take(&mut *slot.pending_keys());
    for event in pending {
        deliver_key(slot, state, event);
    }
}

fn deliver_key<T: Plugin>(slot: &Slot<T>, state: &mut State<T>, event: KeyEvent) {
    let Some(key) = slot.key else { return };
    let host = state.host;
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| key(&mut state.plugin, host, event))) {
        state.panics.log(host, "key", &*panic);
    }
}

unsafe extern "C" fn key_trampoline<T: Plugin>(
    user: *mut c_void,
    vk_code: u32,
    down: i32,
    modifiers: u32,
) {
    // SAFETY: `user` is the `&'static Slot<T>` registered in `init`.
    let slot = unsafe { &*user.cast::<Slot<T>>() };
    let event = KeyEvent {
        key: Key(vk_code),
        down: down != 0,
        modifiers,
    };
    // Never wait for a tick on the window thread: a native the tick calls
    // may itself be waiting on this thread.
    let mut guard = match slot.state.try_lock() {
        Ok(guard) => guard,
        Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(TryLockError::WouldBlock) => {
            let mut pending = slot.pending_keys();
            if pending.len() < MAX_PENDING_KEYS {
                pending.push(event);
            }
            return;
        }
    };
    let Some(state) = running(&mut guard) else {
        return;
    };
    deliver_pending_keys(slot, state);
    deliver_key(slot, state, event);
}

unsafe extern "C" fn hud_trampoline<T: Plugin>(
    user: *mut c_void,
    draw: *const sys::vise_draw_api_v1,
) {
    // SAFETY: `user` is the `&'static Slot<T>` registered in `init`.
    let slot = unsafe { &*user.cast::<Slot<T>>() };
    // SAFETY: VISE passes its draw table, valid for this call, or null.
    let (Some(draw_frame), Some(api)) = (slot.hud, unsafe { draw.as_ref() }) else {
        return;
    };
    if !hud::usable(api) {
        return;
    }
    let guard = match slot.state.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        // A tick or key callback holds the plugin: redraw the last frame.
        Err(TryLockError::WouldBlock) => None,
    };
    if let Some(mut guard) = guard {
        let Some(state) = running(&mut guard) else {
            return;
        };
        let mut cmds = Vec::new();
        let drew = catch_unwind(AssertUnwindSafe(|| {
            draw_frame(&mut state.plugin, &mut Hud::new(api, &mut cmds))
        }));
        if let Err(panic) = drew {
            state.panics.log(state.host, "hud", &*panic);
            cmds.clear();
        }
        // While the plugin is held: stopping it clears this.
        *slot.hud_cache() = cmds;
    }
    hud::replay(api, &slot.hud_cache());
}

/// For the callbacks VISE calls once.
fn log_panic(host: Host, during: &str, panic: &(dyn Any + Send)) {
    host.log(LogLevel::Error, panic_line(during, panic));
}

fn panic_line(during: &str, panic: &(dyn Any + Send)) -> String {
    let message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("<non-string panic>");
    format!("panic in {during}: {message}")
}

#[cfg(test)]
mod tests;
