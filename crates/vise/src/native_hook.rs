//! Typed hooks on native handlers, and direct calls to them.
//!
//! The game runs every script native through a handler that takes the
//! argument cells, the result cells and the argument count. Hooking a
//! handler sees (and can change) every script's calls to that native, on the
//! script thread that made them, as a [`HookedCall`].
//!
//! ```no_run
//! use vise::natives::VEHICLE;
//!
//! vise::native_hook! {
//!     /// Tells every script that one part is on every vehicle.
//!     static FITTED: VEHICLE::_IS_MOD_INSTALLED_ON_VEHICLE = |call, _, item| {
//!         call.forward();
//!         if item == 0x1234 {
//!             call.set_result(true);
//!         }
//!     };
//! }
//!
//! fn install(host: vise::Host) -> vise::Result<()> {
//!     host.hook(&FITTED)?;
//!     Ok(())
//! }
//! ```
//!
//! The arguments and the result have the types of the native's
//! [`Signature`]. A native the catalog has none for needs one first
//! ([`Native::with_signature`]).
//!
//! A detour may also run other natives' handlers ([`Host::handler`],
//! [`HookedCall::call`]): it is on the script thread, as any script calling
//! them. It gets no [`NativeInvoker`](crate::NativeInvoker) all the same, as VISE
//! accepts native calls only during a plugin's tick.
//!
//! VISE 1.1.0 has hooks on Windows (and so under Wine and Proton), but not in
//! its native Linux build: check [`Capability::Hooks`](crate::Capability::Hooks).

use crate::plugin::panic_line;
use crate::{
    Error, FromCells, HookHandle, Host, Native, NativeArg, NativeArgs, NativeCall, Result,
    Signature,
};
use std::ffi::c_void;
use std::fmt;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicPtr, Ordering};

#[cfg(doc)]
use crate::ScriptPointer;

/// The context the game passes a native's handler (`Gta6NativeCallCtx` in
/// VISE's `core_dll.cpp`). Public only for `native_hook!`; plugins see a
/// [`HookedCall`].
#[repr(C)]
#[derive(Debug)]
pub struct NativeCtx {
    args: *mut u64,
    result: *mut u64,
    arg_count: i32,
    reserved: i32,
}

/// The game is Windows code wherever it runs: also on Linux, where `"C"` is
/// another calling convention, its functions take and expect Windows'.
#[cfg(target_arch = "x86_64")]
type Handler = unsafe extern "win64" fn(*mut NativeCtx);
/// Not a processor the game runs on, but one this may be built and tested on.
#[cfg(not(target_arch = "x86_64"))]
type Handler = unsafe extern "C" fn(*mut NativeCtx);

/// A function with [`Handler`]'s calling convention.
#[cfg(target_arch = "x86_64")]
#[doc(hidden)]
#[macro_export]
macro_rules! __handler_fn {
    (unsafe $($function:tt)*) => { unsafe extern "win64" $($function)* };
    ($($function:tt)*) => { extern "win64" $($function)* };
}

#[cfg(not(target_arch = "x86_64"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __handler_fn {
    (unsafe $($function:tt)*) => { unsafe extern "C" $($function)* };
    ($($function:tt)*) => { extern "C" $($function)* };
}

/// One native-handler hook, declared with [`native_hook!`](crate::native_hook)
/// and installed with [`Host::hook`].
#[derive(Debug)]
pub struct NativeHook {
    native: Native,
    detour: Handler,
    /// Written by VISE before the hook goes live.
    original: AtomicPtr<c_void>,
    /// The plugin's, set before the hook goes live.
    host: OnceLock<Host>,
}

impl NativeHook {
    /// # Safety
    /// `detour` must be [`run_detour`] for this native and this hook.
    #[doc(hidden)]
    pub const unsafe fn __new(native: Native, detour: Handler) -> Self {
        Self {
            native,
            detour,
            original: AtomicPtr::new(std::ptr::null_mut()),
            host: OnceLock::new(),
        }
    }

    /// The hooked native, e.g. for its [`name`](Native::name).
    #[must_use]
    pub fn native(&self) -> Native {
        self.native
    }

    /// The handler as it was, once installed: calling it skips this hook.
    fn original(&self) -> Option<Handler> {
        let original = self.original.load(Ordering::Acquire);
        if original.is_null() {
            return None;
        }
        // SAFETY: VISE stored a pointer to code with the handler's own
        // signature, which stays callable for the life of the process.
        Some(unsafe { std::mem::transmute::<*mut c_void, Handler>(original) })
    }
}

/// Result cells given to a handler called directly: as VISE's own native
/// trampoline (`core_dll.cpp`), 16 zeroed cells aligned for AVX2 stores, as
/// some handlers write up to 80 bytes of result.
const RESULT_CELLS: usize = 16;

#[repr(C, align(32))]
struct Cells<const N: usize>([u64; N]);

/// Runs `handler` on `args` and reads its result, from cells this call owns:
/// 32-byte aligned and zeroed, with room for any handler's result.
///
/// # Safety
/// `args` must be valid arguments for the handler's native, `R` what it
/// returns, and this must run on the script thread.
unsafe fn run<R: FromCells>(handler: Handler, args: &mut impl NativeArgs) -> R {
    const {
        assert!(
            R::CELLS <= RESULT_CELLS,
            "more result cells than a handler writes"
        )
    };
    let mut packed = NativeCall::new();
    args.push_all(&mut packed);
    let cells = packed.arg_cells();
    let mut args = Cells([0u64; crate::sys::VISE_NATIVE_MAX_ARGS]);
    args.0[..cells.len()].copy_from_slice(cells);
    let mut result = Cells([0u64; RESULT_CELLS]);
    let mut ctx = NativeCtx {
        args: args.0.as_mut_ptr(),
        result: result.0.as_mut_ptr(),
        arg_count: cells.len() as i32,
        reserved: 0,
    };
    // SAFETY: the context points at live cells this call owns, sized as
    // VISE sizes them; that `args` and `R` are the native's is the caller's
    // contract.
    unsafe {
        handler(&mut ctx);
        R::from_cells(&result.0[..R::CELLS])
    }
}

/// A native's handler, from [`Host::handler`], for [`HookedCall::call`] to run.
pub struct HandlerFn<S> {
    handler: Handler,
    signature: PhantomData<S>,
}

impl<S> Clone for HandlerFn<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for HandlerFn<S> {}

impl<S> fmt::Debug for HandlerFn<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "HandlerFn({:#x})", self.handler as usize)
    }
}

/// A script's call to a hooked native of signature `S`, as the hook's body (its
/// detour) is given it: to pass on to the game, answer, or both.
///
/// What runs the game's code takes it as `&mut` ([`forward`](Self::forward),
/// [`ask`](Self::ask), [`call`](Self::call)), so nothing borrowed from it, such
/// as a list the native answered ([`ScriptPointer::list`]), is used after that.
#[derive(Debug)]
pub struct HookedCall<'c, S> {
    ctx: &'c mut NativeCtx,
    original: Handler,
    forwarded: bool,
    /// Whether the lists `forward` brought are still there: no native has run
    /// since.
    list_is_there: bool,
    signature: PhantomData<S>,
}

impl<'c, S: Signature> HookedCall<'c, S> {
    /// The argument cells the script passed, as they are, including any
    /// beyond the signature's.
    #[must_use]
    pub fn cells(&self) -> &[u64] {
        let Ok(count) = usize::try_from(self.ctx.arg_count) else {
            return &[];
        };
        if self.ctx.args.is_null() {
            return &[];
        }
        // SAFETY: the game's argument array holds `arg_count` cells, and the
        // script that owns them is blocked in this call.
        unsafe { std::slice::from_raw_parts(self.ctx.args, count) }
    }

    /// The arguments, if the script passed enough cells for them.
    fn given(&self) -> Option<S::Given<'c>> {
        let cells = self.cells().get(..S::Given::<'c>::CELLS)?;
        // SAFETY: the native's own arguments, of its signature's types, and
        // the script that passed them waits for the whole call.
        Some(unsafe { S::Given::<'c>::from_cells(cells) })
    }

    /// The first result cell, as the handler (or the detour) left it.
    #[must_use]
    pub fn result_cell(&self) -> Option<u64> {
        // SAFETY: the game's result cell for this call, or null.
        unsafe { self.ctx.result.as_ref() }.copied()
    }

    /// The result, as the handler (or the detour) left it: nothing useful
    /// before [`forward`](Self::forward). `None` if the call has no place for
    /// one.
    #[must_use]
    pub fn result(&self) -> Option<S::Ret> {
        if self.ctx.result.is_null() {
            return None;
        }
        // SAFETY: the game's result cells for this call, as many as the
        // native returns; its signature says how many that is and of what.
        Some(unsafe {
            let cells = std::slice::from_raw_parts(self.ctx.result, S::Ret::CELLS);
            S::Ret::from_cells(cells)
        })
    }

    /// Replaces the result; false if the call has no place for one.
    pub fn set_result(&mut self, value: S::Ret) -> bool
    where
        S::Ret: NativeArg,
    {
        if self.ctx.result.is_null() {
            return false;
        }
        let mut packed = NativeCall::new();
        packed.push(value);
        let cells = packed.arg_cells();
        // SAFETY: as in `result`; never more cells than the native returns.
        let result = unsafe { std::slice::from_raw_parts_mut(self.ctx.result, S::Ret::CELLS) };
        let len = result.len().min(cells.len());
        result[..len].copy_from_slice(&cells[..len]);
        true
    }

    /// Runs the game's handler on this call's own cells. May be called more
    /// than once.
    pub fn forward(&mut self) {
        self.forwarded = true;
        self.list_is_there = true;
        // SAFETY: the game's own context for this native's handler, with the
        // cells the script passed.
        unsafe { (self.original)(self.ctx) }
    }

    /// Whether [`forward`](Self::forward) ran.
    #[must_use]
    pub fn forwarded(&self) -> bool {
        self.forwarded
    }

    pub(crate) fn list_is_there(&self) -> bool {
        self.list_is_there
    }

    /// Asks the game's handler something else, with this call's pointers if
    /// need be: `call.ask((vehicle, OTHER_SLOT, filter, out))`. Returns what it
    /// answers; this call's own result stays as it is. A list it answers into
    /// `out` takes the place of the one there for the script, but this hook can't
    /// read it, nor any from before ([`ScriptPointer::list`]). To read one,
    /// [`call`](Self::call) this native's [`handler`](Host::handler) instead.
    pub fn ask(&mut self, mut args: S::Given<'_>) -> S::Ret {
        self.list_is_there = false;
        // SAFETY: this native's own handler and types, on the script thread
        // (detours run there). Pointers among the arguments are ones a script
        // passed for the same kind of parameter, in a call that has not ended.
        unsafe { run(self.original, &mut args) }
    }

    /// Runs another native's handler, from [`Host::handler`], and returns
    /// its result. A list it answers is copied into its
    /// [`OutArray`](crate::rage::OutArray). One this call's own native answered can't
    /// be read any more ([`ScriptPointer::list`]).
    pub fn call<T: Signature>(&mut self, handler: HandlerFn<T>, mut args: T::Args<'_>) -> T::Ret {
        self.list_is_there = false;
        // SAFETY: the arguments and the result are the native's signature's,
        // vouched for by `Native::with_signature`'s caller; detours run on the
        // script thread. The native has just returned when `answered` runs.
        unsafe {
            let result = run(handler.handler, &mut args);
            T::answered(&mut args);
            result
        }
    }
}

/// `body` as it is, its parameters' types taken from the native's signature.
#[doc(hidden)]
pub fn detour_body<S, F>(_native: Native<S>, body: F) -> F
where
    S: Signature,
    F: for<'c> FnOnce(&mut HookedCall<'c, S>, S::Given<'c>),
{
    body
}

/// Body of every detour [`native_hook!`](crate::native_hook) generates.
///
/// # Safety
/// `ctx` must be the context the game passed to the handler of `native`,
/// which `hook` hooks.
#[doc(hidden)]
pub unsafe fn run_detour<S: Signature>(
    _native: Native<S>,
    hook: &NativeHook,
    ctx: *mut NativeCtx,
    body: impl for<'c> FnOnce(&mut HookedCall<'c, S>, S::Given<'c>),
) {
    let (Some(original), Some(host)) = (hook.original(), hook.host.get()) else {
        return;
    };
    // SAFETY: per the contract; the game's context is plain data.
    let Some(ctx) = (unsafe { ctx.as_mut() }) else {
        return;
    };
    let mut detour = HookedCall {
        ctx,
        original,
        forwarded: false,
        list_is_there: false,
        signature: PhantomData,
    };
    let Some(given) = detour.given().filter(|_| !host.has_stopped()) else {
        detour.forward();
        return;
    };
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| body(&mut detour, given))) {
        host.stop(panic_line(hook.native.name(), &*panic));
        if !detour.forwarded {
            detour.forward();
        }
    }
}

/// Declares a [`NativeHook`] static on a [`Native`] and its detour:
///
/// ```
/// use vise::natives::VEHICLE;
///
/// vise::native_hook! {
///     static LISTS: VEHICLE::_GET_MOD_ITEMS_FOR_SLOT = |call, vehicle, slot, filter, out| {
///         call.forward();
///         let _ = (vehicle, slot, filter.hashes(), out.hashes(call));
///     };
///     static SLOTS: VEHICLE::_GET_VEHICLE_MOD_ITEM_SLOT = |call, _| call.forward();
/// }
/// ```
///
/// `call` is a [`&mut HookedCall`](HookedCall). After it comes a name, or `_`, for
/// each of the native's parameters, whose types are those its
/// [`Signature`](crate::Signature) gives a hook (see [`Param`](crate::Param)). A
/// call with fewer cells than they need is forwarded untouched and the body
/// does not run.
///
/// What a script passed a pointer to is there only while it waits in the
/// call, so pointers and lists can't be kept:
///
/// ```compile_fail,E0521
/// use std::cell::Cell;
/// use vise::rage::LiveArray;
///
/// thread_local!(static KEPT: Cell<LiveArray<'static>> = const { Cell::new(LiveArray::NULL) });
///
/// vise::native_hook! {
///     static LISTS: vise::natives::VEHICLE::_GET_MOD_ITEMS_FOR_SLOT = |call, _, _, filter, _| {
///         KEPT.set(filter);
///         call.forward();
///     };
/// }
/// ```
///
/// The body decides whether and when the game's handler runs
/// ([`HookedCall::forward`]). A panic in the body stops the plugin
/// ([`Plugin`](crate::Plugin)); if the handler had not run yet, it runs then, so
/// the game still gets an answer.
#[macro_export]
macro_rules! native_hook {
    ($(
        $(#[$meta:meta])*
        $vis:vis static $name:ident: $native:path =
            |$call:ident $(, $arg:pat_param)* $(,)?| $body:expr;
    )*) => {$(
        $(#[$meta])*
        $vis static $name: $crate::NativeHook = {
            // Not an `unsafe fn`, though only the game may call it, so that
            // the body's own unsafe operations need their own `unsafe`.
            $crate::__handler_fn! {
                fn detour(ctx: *mut $crate::__private::NativeCtx) {
                    let body = $crate::__private::detour_body($native, |$call, ($($arg,)*)| {
                        $body;
                    });
                    // SAFETY: `Host::hook` installs this detour only on the
                    // handler of the native it was declared for.
                    unsafe { $crate::__private::run_detour($native, &$name, ctx, body) }
                }
            }
            // SAFETY: the detour just above, which runs `run_detour`.
            unsafe { $crate::NativeHook::__new($native.untyped(), detour) }
        };
    )*};
}

/// Bytes read to check a handler's start.
const HANDLER_PROLOGUE: usize = 16;

/// Whether `bytes` start like the game's native handlers (1.0.2.1):
/// `push rsi; push rdi; sub rsp, imm8/imm32; cmp dword [rcx+0x10], 0`, the
/// last being the argument-count check.
fn looks_like_native_handler(bytes: &[u8]) -> bool {
    let short = bytes.len() >= 10
        && bytes[..5] == [0x56, 0x57, 0x48, 0x83, 0xEC]
        && bytes[6..10] == [0x83, 0x79, 0x10, 0x00];
    let long = bytes.len() >= 13
        && bytes[..5] == [0x56, 0x57, 0x48, 0x81, 0xEC]
        && bytes[9..13] == [0x83, 0x79, 0x10, 0x00];
    short || long
}

impl Host {
    /// Where `native`'s handler is (relative to the game's executable, and in
    /// memory), after checking VISE matched the build its address is for and
    /// the code there starts like a handler; with the bytes read. Errors name
    /// the native.
    fn find_handler(&self, native: Native) -> Result<Found> {
        let name = native.name();
        let (Some(rva), Some(build)) = (native.handler_rva(), native.build()) else {
            return Err(Error::msg(format!(
                "{name}: no handler address is known for it"
            )));
        };
        let image = self.game_executable().map_err(|e| e.context(name))?;
        image.require_build(build).map_err(|e| e.context(name))?;
        let bytes = image.read(rva, HANDLER_PROLOGUE).ok_or_else(|| {
            Error::msg(format!(
                "{name}: code at {rva:#x} is outside the game's executable or unreadable"
            ))
        })?;
        if !looks_like_native_handler(&bytes) {
            let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
            return Err(Error::msg(format!(
                "{name}: code at {rva:#x} does not look like a native handler \
                 (hooked by another plugin?): {}",
                hex.join(" ")
            )));
        }
        Ok(Found {
            rva,
            address: image.base() + rva,
            bytes,
        })
    }

    /// `native`'s handler, to call directly from a detour
    /// ([`HookedCall::call`]), where there is no
    /// [`NativeInvoker`](crate::NativeInvoker). Checks as [`Host::hook`] does; a
    /// handler another hook already patched fails the check, so look up handlers
    /// before hooking them. Calls go through no hook.
    pub fn handler<S: Signature>(&self, native: Native<S>) -> Result<HandlerFn<S>> {
        let found = self.find_handler(native.untyped())?;
        // SAFETY: the address of a native handler (vouched for by
        // `Native::with_signature`'s caller, and its start checked above),
        // which has the `Handler` signature and stays mapped for the life of
        // the process.
        let handler = unsafe { std::mem::transmute::<usize, Handler>(found.address as usize) };
        Ok(HandlerFn {
            handler,
            signature: PhantomData,
        })
    }

    /// Installs `hook` on its native's handler, after checking that VISE
    /// matched the build the handler address is for and that the code there
    /// starts like a handler (VISE checks those bytes again as it writes the
    /// hook). Errors name the native.
    ///
    /// Needs [`Capability::Hooks`](crate::Capability::Hooks). VISE removes
    /// the hook when it unloads the plugin.
    pub fn hook(&self, hook: &'static NativeHook) -> Result<HookHandle> {
        let Found { rva, bytes, .. } = self.find_handler(hook.native)?;
        // SAFETY: the handler of the hook's native: `native_hook!` takes
        // only a native with a signature, so its address was vouched for.
        unsafe { self.register_native(hook, rva, &bytes) }
    }

    /// Registers `hook` at `rva`, VISE checking the code there is `expected`.
    ///
    /// # Safety
    /// `rva` must be where the handler of `hook`'s native is.
    unsafe fn register_native(
        &self,
        hook: &'static NativeHook,
        rva: u64,
        expected: &[u8],
    ) -> Result<HookHandle> {
        let _ = hook.host.set(*self);
        let had_original = hook.original().is_some();
        // SAFETY: the detour has the handler signature (one context
        // pointer) and never unwinds; `original` is a 'static slot of that
        // function-pointer type; the address is the caller's contract.
        let registered = unsafe {
            self.register_hook(
                rva,
                hook.detour as *mut c_void,
                hook.original.as_ptr(),
                expected,
            )
        };
        if registered.is_err() && !had_original {
            // VISE writes the original before the hook goes live, so it may
            // be there though the hook is not. A hook that was live before
            // still needs it.
            hook.original.store(std::ptr::null_mut(), Ordering::Release);
        }
        registered.map_err(|e| e.context(hook.native.name()))
    }
}

/// A handler [`Host::find_handler`] found and checked.
struct Found {
    rva: u64,
    address: u64,
    bytes: Vec<u8>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::undocumented_unsafe_blocks)] // every unsafe call targets the fakes below

    use super::*;
    use crate::host::HostSlot;
    use crate::rage::{Array, ArrayError, OutArray};
    use crate::{In, Out};
    use crate::{NativeHandle, NativeHash, sys};
    use std::ptr::NonNull;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU32;

    /// What the fake `register_hook` saw: (rva, detour, expected bytes).
    static REGISTERED: Mutex<Vec<(u64, usize, Vec<u8>)>> = Mutex::new(Vec::new());
    /// Calls the fake handler saw: (args, result written).
    static HANDLED: Mutex<Vec<Vec<u64>>> = Mutex::new(Vec::new());

    // Stands in for a game handler: records its arguments, returns their sum.
    crate::__handler_fn! {
        unsafe fn fake_handler(ctx: *mut NativeCtx) {
            let ctx = unsafe { &mut *ctx };
            let args = unsafe { std::slice::from_raw_parts(ctx.args, ctx.arg_count as usize) };
            HANDLED.lock().unwrap().push(args.to_vec());
            unsafe { *ctx.result = args.iter().sum() };
        }
    }

    unsafe extern "C" fn register_hook(
        _: *mut c_void,
        desc: *const sys::vise_hook_desc_v1,
        out: *mut sys::vise_handle_t,
    ) -> sys::vise_status_t {
        let desc = unsafe { &*desc };
        let expected = if desc.expected.is_null() {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(desc.expected, desc.expected_len as usize) }
                .to_vec()
        };
        REGISTERED
            .lock()
            .unwrap()
            .push((desc.target_rva, desc.detour as usize, expected));
        unsafe { *desc.original = fake_handler as *mut c_void };
        unsafe {
            out.write(sys::vise_handle_t {
                id: 1,
                generation: 1,
            })
        };
        sys::VISE_OK
    }

    fn host(api: &'static sys::vise_host_api_v1) -> Host {
        let slot: &'static HostSlot = Box::leak(Box::new(HostSlot::new("Test")));
        unsafe { slot.open(NonNull::from(api)) }
    }

    fn table() -> &'static sys::vise_host_api_v1 {
        let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        api.size = size_of::<sys::vise_host_api_v1>() as u32;
        api.register_hook = Some(register_hook);
        Box::leak(Box::new(api))
    }

    /// Calls the installed detour the way the game would.
    fn game_call(hook: &NativeHook, args: &mut [u64]) -> u64 {
        let mut result = [0u64; 1];
        let mut ctx = NativeCtx {
            args: args.as_mut_ptr(),
            result: result.as_mut_ptr(),
            arg_count: args.len() as i32,
            reserved: 0,
        };
        unsafe { (hook.detour)(&mut ctx) };
        result[0]
    }

    /// Declares a native of the fake game.
    const fn native<S: Signature>(name: &'static str) -> Native<S> {
        unsafe { Native::new(name, NativeHash(0)).with_signature() }
    }

    const DOUBLED_NATIVE: Native<fn() -> u64> = native("TEST::DOUBLED");
    const ASKS_NATIVE: Native<fn(u32, u64) -> u32> = native("TEST::ASKS");
    const TYPED_NATIVE: Native<fn(NativeHandle, bool) -> u64> = native("TEST::TYPED");
    const FLAG_NATIVE: Native<fn(u32) -> bool> = native("TEST::FLAG");
    const HANDLE_NATIVE: Native<fn(u32) -> NativeHandle> = native("TEST::HANDLE");
    const NOTHING_NATIVE: Native<fn(u32)> = native("TEST::NOTHING");

    crate::native_hook! {
        static DOUBLED: DOUBLED_NATIVE = |call| {
            call.forward();
            let sum = call.result().unwrap();
            call.set_result(sum * 2);
        };
        static ASKS: ASKS_NATIVE = |call, first, second| {
            assert_eq!((first, second), (1, 2));
            call.forward();
            assert_eq!(call.ask((10, second)), 12);
            assert_eq!(call.result(), Some(3), "this call's result stays");
            let other = HandlerFn { handler: fake_handler, signature: PhantomData::<fn(u32) -> u32> };
            assert_eq!(call.call(other, 5), 5);
        };
        static TYPED: TYPED_NATIVE = |call, handle, flag| {
            call.forward();
            call.set_result(handle.lo + handle.hi + u64::from(flag));
        };
        static FLAG: FLAG_NATIVE = |call, _| {
            call.forward();
            let set = call.result().unwrap();
            assert!(call.set_result(!set));
        };
        static HANDLE: HANDLE_NATIVE = |call, _| {
            let NativeHandle { lo, hi } = call.result().unwrap();
            assert!(call.set_result(NativeHandle { lo: hi, hi: lo }));
        };
        static NOTHING: NOTHING_NATIVE = |call, first| {
            assert_eq!(call.cells(), [u64::from(first), 8, 9]);
            assert_eq!(call.result(), Some(()));
            call.forward();
            assert_eq!(call.result_cell(), Some(24));
        };
    }

    #[test]
    fn detours_forward_and_change_calls() {
        let host = host(table());
        assert!(DOUBLED.original().is_none());
        unsafe {
            host.register_native(&DOUBLED, 0x100, &[]).unwrap();
            host.register_native(&ASKS, 0x200, &[0x56, 0x57]).unwrap();
            host.register_native(&TYPED, 0x400, &[]).unwrap();
            host.register_native(&FLAG, 0x500, &[]).unwrap();
            host.register_native(&HANDLE, 0x600, &[]).unwrap();
            host.register_native(&NOTHING, 0x700, &[]).unwrap();
        }
        assert!(DOUBLED.original().is_some());
        assert_eq!(DOUBLED.native().name(), "TEST::DOUBLED");
        {
            let registered = REGISTERED.lock().unwrap();
            // Another test registers hooks too, in any order.
            let expected = |rva| {
                let hook = registered.iter().find(|(at, ..)| *at == rva);
                hook.map(|(.., expected)| expected.as_slice())
            };
            assert_eq!(expected(0x100), Some(&[][..]));
            assert_eq!(expected(0x200), Some(&[0x56, 0x57][..]));
        }

        assert_eq!(game_call(&DOUBLED, &mut [1, 2]), 6);
        assert_eq!(game_call(&ASKS, &mut [1, 2]), 3);
        assert_eq!(game_call(&NOTHING, &mut [7, 8, 9]), 24);

        // Typed arguments: the body runs only with enough cells.
        assert_eq!(
            game_call(&TYPED, &mut [1, 2, 0x100]),
            3,
            "bool reads the low byte"
        );
        assert_eq!(game_call(&TYPED, &mut [1, 2, 1]), 4);
        assert_eq!(game_call(&TYPED, &mut [1, 2]), 3, "forwarded untouched");

        // A bool result is read from the low byte and written as a whole cell.
        assert_eq!(game_call(&FLAG, &mut [0x100]), 1);
        assert_eq!(game_call(&FLAG, &mut [0x101]), 0);

        // A two-cell result is read and written whole.
        let (mut args, mut result) = ([0u64], [1u64, 2, 3]);
        let mut ctx = NativeCtx {
            args: args.as_mut_ptr(),
            result: result.as_mut_ptr(),
            arg_count: 1,
            reserved: 0,
        };
        unsafe { (HANDLE.detour)(&mut ctx) };
        assert_eq!(result, [2, 1, 3]);
        assert!(!host.has_stopped(), "no hook panicked");
    }

    #[test]
    fn a_panic_in_a_hook_stops_the_plugin_and_its_hooks() {
        const PANICS_NATIVE: Native<fn(u32) -> u64> = native("TEST::PANICS");
        static LOGS: Mutex<Vec<String>> = Mutex::new(Vec::new());
        /// How often the game's handler ran.
        static RAN: AtomicU32 = AtomicU32::new(0);

        unsafe extern "C" fn log(_: *mut c_void, _: i32, line: sys::vise_str_view_t) {
            let line = String::from_utf8_lossy(unsafe { line.as_bytes() }).into_owned();
            LOGS.lock().unwrap().push(line);
        }
        crate::__handler_fn! {
            unsafe fn counted_handler(ctx: *mut NativeCtx) {
                RAN.fetch_add(1, Ordering::Relaxed);
                unsafe { *(*ctx).result = 5 };
            }
        }
        unsafe extern "C" fn register_counted(
            _: *mut c_void,
            desc: *const sys::vise_hook_desc_v1,
            _: *mut sys::vise_handle_t,
        ) -> sys::vise_status_t {
            unsafe { *(*desc).original = counted_handler as *mut c_void };
            sys::VISE_OK
        }
        crate::native_hook! {
            static BEFORE: PANICS_NATIVE = |_call, _| panic!("before forward");
            static AFTER: PANICS_NATIVE = |call, _| {
                call.forward();
                panic!("after forward");
            };
            static CHANGES: PANICS_NATIVE = |call, _| {
                call.forward();
                call.set_result(6);
            };
        }
        let mut api = *table();
        api.log = Some(log);
        api.register_hook = Some(register_counted);
        let api: &'static _ = Box::leak(Box::new(api));
        let (first, second) = (host(api), host(api));
        unsafe {
            first.register_native(&BEFORE, 0xA00, &[]).unwrap();
            first.register_native(&CHANGES, 0xB00, &[]).unwrap();
            second.register_native(&AFTER, 0xC00, &[]).unwrap();
        }
        assert_eq!(game_call(&CHANGES, &mut [1]), 6);
        RAN.store(0, Ordering::Relaxed);
        // However it goes, the game's handler runs once for each call.
        for (hook, ran) in [(&BEFORE, 1), (&BEFORE, 2), (&CHANGES, 3), (&AFTER, 4)] {
            assert_eq!(game_call(hook, &mut [1]), 5);
            assert_eq!(RAN.load(Ordering::Relaxed), ran);
        }
        assert!(first.has_stopped() && second.has_stopped());
        assert_eq!(
            *LOGS.lock().unwrap(),
            [
                "Test: stopped: panic in TEST::PANICS: before forward",
                "Test: stopped: panic in TEST::PANICS: after forward"
            ]
        );
    }

    /// Writes the original, then fails, as if patching the code failed.
    unsafe extern "C" fn register_hook_halfway(
        _: *mut c_void,
        desc: *const sys::vise_hook_desc_v1,
        _: *mut sys::vise_handle_t,
    ) -> sys::vise_status_t {
        unsafe { *(*desc).original = fake_handler as *mut c_void };
        sys::VISE_ERR_INTERNAL
    }

    #[test]
    fn a_hook_that_failed_has_no_original() {
        const HALF_NATIVE: Native<fn()> = native("TEST::HALF");
        crate::native_hook! {
            static HALF: HALF_NATIVE = |call| call.forward();
        }
        let mut api = *table();
        api.register_hook = Some(register_hook_halfway);
        let failing = host(Box::leak(Box::new(api)));
        assert!(unsafe { failing.register_native(&HALF, 0x800, &[]) }.is_err());
        assert!(HALF.original().is_none());
        // Hooking it again fails too, but the first hook is live and calls it.
        unsafe { host(table()).register_native(&HALF, 0x800, &[]) }.unwrap();
        assert!(unsafe { failing.register_native(&HALF, 0x800, &[]) }.is_err());
        assert!(HALF.original().is_some());
    }

    // Writes 10 result cells with an aligned AVX-width store's footprint and
    // checks its buffers' alignment.
    crate::__handler_fn! {
        unsafe fn wide_handler(ctx: *mut NativeCtx) {
            let ctx = unsafe { &mut *ctx };
            assert_eq!(ctx.result as usize % 32, 0);
            assert_eq!(ctx.args as usize % 32, 0);
            let args = unsafe { std::slice::from_raw_parts(ctx.args, ctx.arg_count as usize) };
            let result = unsafe { std::slice::from_raw_parts_mut(ctx.result, 10) };
            for (n, cell) in result.iter_mut().enumerate() {
                *cell = args[0] + n as u64;
            }
        }
    }

    #[test]
    fn direct_calls_own_a_full_result_buffer() {
        let handle: NativeHandle = unsafe { run(wide_handler, &mut 7u32) };
        assert_eq!(handle, NativeHandle { lo: 7, hi: 8 });
    }

    /// An array of the fake game's: a header, then packed hashes.
    #[repr(C, align(8))]
    #[derive(Clone, Copy)]
    struct GameArray {
        header: [u64; 5],
        data: [u32; 4],
    }

    impl GameArray {
        fn new(items: &[u32]) -> Self {
            let mut data = [0; 4];
            data[..items.len()].copy_from_slice(items);
            Self {
                header: [0, 4 << 32 | items.len() as u64, 4, 0x21, 0],
                data,
            }
        }
    }

    /// The one list the fake game has room for: each answer takes the place of
    /// the one before.
    static ANSWER: Mutex<GameArray> = Mutex::new(GameArray {
        header: [0; 5],
        data: [0; 4],
    });

    // `(key, filter, cell)`: answers `[key, filter's elements...]`, or no list
    // for key 0.
    crate::__handler_fn! {
        unsafe fn lists_handler(ctx: *mut NativeCtx) {
            let ctx = unsafe { &mut *ctx };
            let args = unsafe { std::slice::from_raw_parts(ctx.args, 3) };
            let filter = unsafe { &*(args[1] as *const GameArray) };
            let mut items = vec![args[0] as u32];
            items.extend(&filter.data[..filter.header[1] as u32 as usize]);
            let mut answer = ANSWER.lock().unwrap();
            *answer = GameArray::new(&items);
            let list = if args[0] == 0 { 0 } else { std::ptr::from_mut(&mut *answer) as u64 };
            unsafe { *(args[2] as *mut u64) = list };
        }
    }

    type Lists = fn(u32, In<Array>, Out<Array>);
    const LISTS_NATIVE: Native<Lists> = native("TEST::LISTS");

    crate::native_hook! {
        static LISTS: LISTS_NATIVE = |call, key, filter, out| {
            assert_eq!(out.hashes(call), Err(ArrayError::NotAnswered));
            assert_eq!(filter.hashes(), Ok(vec![8, 9]), "there from the start");
            call.forward();
            if key == 0 {
                assert!(out.list(call).unwrap().is_null());
                assert_eq!(out.read(call).unwrap_err(), ArrayError::Null);
                assert_eq!(out.hashes(call), Ok(vec![]));
                return;
            }
            let list = out.list(call).unwrap();
            assert_eq!(list.hashes(), Ok(vec![key, 8, 9]));
            // Only `forward` is sure to answer into every cell.
            call.ask((5, filter, out));
            assert_eq!(out.hashes(call), Err(ArrayError::Outdated));
            call.forward();
            assert_eq!(out.hashes(call), Ok(vec![key, 8, 9]));

            // A list of one's own is a copy: later answers leave it alone.
            let lists = HandlerFn { handler: lists_handler, signature: PhantomData::<Lists> };
            let (mut one, mut two) = (OutArray::new(), OutArray::new());
            assert_eq!(one.hashes(), Err(ArrayError::NotAnswered));
            call.call(lists, (6, filter, &mut one));
            call.call(lists, (7, filter, &mut two));
            assert_eq!(one.hashes(), Ok(vec![6, 8, 9]));
            assert_eq!(two.array().unwrap().count, 3);
            call.call(lists, (0, filter, &mut one));
            assert_eq!(one.into_array().unwrap_err(), ArrayError::Null);

            // But those answers took the place of the script's list.
            assert_eq!(out.hashes(call), Err(ArrayError::Outdated));
            call.ask((4, filter, out));
        };
    }

    #[test]
    fn hooks_read_lists_once_they_are_answered() {
        let mut api = *table();
        api.register_hook = Some(register_lists_hook);
        let host = host(Box::leak(Box::new(api)));
        unsafe { host.register_native(&LISTS, 0x900, &[]) }.unwrap();
        let filter = GameArray::new(&[8, 9]);
        // What a script's cell holds before the call is no list.
        let mut cell = 0x1234_5678_u64;
        game_call(
            &LISTS,
            &mut [
                3,
                std::ptr::from_ref(&filter) as u64,
                std::ptr::from_mut(&mut cell) as u64,
            ],
        );
        assert_ne!(cell, 0x1234_5678, "the script gets the last list asked for");
        assert_eq!(ANSWER.lock().unwrap().data[0], 4);
        // No list at all.
        let cells = [&raw const filter as u64, &raw mut cell as u64];
        game_call(&LISTS, &mut [0, cells[0], cells[1]]);
        assert!(!host.has_stopped(), "the hook did not panic");
    }

    unsafe extern "C" fn register_lists_hook(
        _: *mut c_void,
        desc: *const sys::vise_hook_desc_v1,
        out: *mut sys::vise_handle_t,
    ) -> sys::vise_status_t {
        unsafe {
            *(*desc).original = lists_handler as *mut c_void;
            out.write(sys::vise_handle_t {
                id: 2,
                generation: 1,
            });
        }
        sys::VISE_OK
    }

    #[test]
    fn errors_name_the_native() {
        let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        api.size = size_of::<sys::vise_host_api_v1>() as u32;
        let host = host(Box::leak(Box::new(api)));
        const NOWHERE_NATIVE: Native<fn()> = native("TEST::NOWHERE");
        const UNUSED_NATIVE: Native<fn()> = unsafe {
            Native::new("TEST::UNUSED", NativeHash(0))
                .with_handler(0, "test")
                .with_signature()
        };
        crate::native_hook! {
            static NOWHERE: NOWHERE_NATIVE = |call| call.forward();
            static UNUSED: UNUSED_NATIVE = |call| call.forward();
        }
        let err = host.hook(&NOWHERE).unwrap_err();
        assert_eq!(
            err.to_string(),
            "TEST::NOWHERE: no handler address is known for it"
        );
        let err = host.hook(&UNUSED).unwrap_err();
        assert_eq!(err.to_string(), "TEST::UNUSED: not_supported");
        assert_eq!(*err.root(), Error::NotSupported);
        let err = host.handler(UNUSED_NATIVE).unwrap_err();
        assert_eq!(err.to_string(), "TEST::UNUSED: not_supported");
    }

    #[test]
    fn recognises_handler_prologues() {
        // Made up: the start of a handler, then `nop`s.
        let short = [
            0x56, 0x57, 0x48, 0x83, 0xEC, 0x40, 0x83, 0x79, 0x10, 0x00, 0x90, 0x90,
        ];
        let long = [
            0x56, 0x57, 0x48, 0x81, 0xEC, 0x00, 0x02, 0x00, 0x00, 0x83, 0x79, 0x10, 0x00, 0x90,
        ];
        // No argument-count check.
        let other = [
            0x56, 0x57, 0x48, 0x83, 0xEC, 0x40, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90,
        ];
        assert!(looks_like_native_handler(&short));
        assert!(looks_like_native_handler(&long));
        assert!(!looks_like_native_handler(&other));
        assert!(!looks_like_native_handler(&short[..8]));
    }
}
