use crate::{
    Error, FromCells, Host, Native, NativeArgs, NativeCall, NativeHash, Result, Signature,
};
use std::marker::PhantomData;

/// Calls natives, the functions the game gives its scripts.
///
/// VISE accepts native calls from a plugin only on the game's script thread, and
/// only while it runs the plugin's tick. So only
/// [`Plugin::tick`](crate::Plugin::tick) is given one of these, and calling a
/// native ([`call`](Self::call)) is a method on it: where there is no
/// `NativeInvoker`, there is no way to call one by mistake.
///
/// It is the plugin's [`Host`] with two rules for the compiler, and copying it or
/// passing it to your own functions costs next to nothing:
///
/// ```no_run
/// use vise::natives::{PED, PLAYER};
/// use vise::{NativeHandle, NativeInvoker};
///
/// /// Takes one, so it can only be called in a tick.
/// fn vehicle(natives: NativeInvoker<'_>) -> vise::Result<Option<NativeHandle>> {
///     let Some(ped) = natives.call(PLAYER::PLAYER_PED_ID, ())? else {
///         return Ok(None);
///     };
///     natives.call(PED::GET_VEHICLE_PED_IS_USING, (ped, false))
/// }
/// ```
///
/// # The two rules
///
/// It ends with the tick (`'tick`), so it can't be kept for later:
///
/// ```compile_fail
/// # use vise::NativeInvoker;
/// fn keep(kept: &mut Option<NativeInvoker<'static>>, natives: NativeInvoker<'_>) {
///     *kept = Some(natives);
/// }
/// ```
///
/// And it can't be used on another thread:
///
/// ```compile_fail,E0277
/// # use vise::{NativeInvoker, natives::PLAYER};
/// fn elsewhere(natives: NativeInvoker<'_>) {
///     std::thread::scope(|threads| {
///         threads.spawn(|| natives.call(PLAYER::PLAYER_PED_ID, ()));
///     });
/// }
/// ```
///
/// # Everywhere else
///
/// The other callbacks are given a [`Host`] or less, which can't call natives.
/// Note there what is to be done, and do it in the next tick:
///
/// ```no_run
/// use vise::natives::PLAYER;
/// use vise::{Host, Hotkey, Key, KeyEvent, KeyboardPlugin, NativeInvoker, Plugin, PluginInfo};
///
/// struct WhoAmI {
///     asked: bool,
/// }
///
/// impl Plugin for WhoAmI {
///     const INFO: PluginInfo = PluginInfo::new("Who am I", "0.1.0", "me");
///
///     fn init(_: Host) -> vise::Result<Self> {
///         Ok(Self { asked: false })
///     }
///
///     fn tick(&mut self, natives: NativeInvoker<'_>, _: f64) -> vise::Result<()> {
///         if std::mem::take(&mut self.asked) {
///             let ped = natives.call(PLAYER::PLAYER_PED_ID, ())?;
///             log::info!("the player is {ped:?}");
///         }
///         Ok(())
///     }
/// }
///
/// impl KeyboardPlugin for WhoAmI {
///     fn key(&mut self, _: Host, event: KeyEvent) {
///         self.asked |= event.is(Hotkey::new(Key::P)); // no natives here
///     }
/// }
///
/// vise::plugin!(WhoAmI);
/// ```
///
/// Nor is a hook on a native ([`native_hook!`](crate::native_hook)) given one. It
/// runs on the script thread, but not in the plugin's tick, and VISE accepts no
/// native calls from it. Its [`HookedCall`](crate::HookedCall) runs the game's own
/// handlers instead.
///
/// # The name, and other crates with this pattern
///
/// VISE's C++ SDK has a `NativeInvoker` that calls natives too. This one also
/// proves where the code runs, which is often called a token: `pyo3`'s
/// `Python<'py>` is the same idea for a thread that may use the Python
/// interpreter, and `objc2`'s `MainThreadMarker` for the main thread.
#[derive(Debug, Clone, Copy)]
pub struct NativeInvoker<'tick> {
    host: Host,
    /// A raw pointer, so neither `Send` nor `Sync`.
    tick: PhantomData<(&'tick (), *const ())>,
}

impl NativeInvoker<'_> {
    /// A `NativeInvoker` where none is given, for code VISE lets call natives
    /// some other way, e.g. a script fiber registered through
    /// [`Host::with_raw`].
    ///
    /// # Safety
    /// This must run on the game's script thread, where VISE allows native
    /// calls, for as long as the result is used.
    #[must_use]
    pub const unsafe fn new_unchecked(host: Host) -> Self {
        Self {
            host,
            tick: PhantomData,
        }
    }

    /// The plugin's connection to VISE, for everything but native calls.
    #[must_use]
    pub const fn host(self) -> Host {
        self.host
    }

    /// Calls a native with its own arguments and returns its result:
    ///
    /// ```no_run
    /// use vise::natives::VEHICLE;
    /// use vise::rage::OutArray;
    /// use vise::{NativeHandle, NativeInvoker};
    ///
    /// fn presets(natives: NativeInvoker<'_>, vehicle: NativeHandle) -> vise::Result<Vec<u32>> {
    ///     let mut presets = OutArray::new();
    ///     natives.call(VEHICLE::_GET_SHOP_VEHICLE_PRESETS, (vehicle, &mut presets))?;
    ///     Ok(presets.hashes()?) // copied out as the native returned
    /// }
    /// ```
    ///
    /// The native's [`Signature`] says what it takes; anything else does not
    /// compile:
    ///
    /// ```compile_fail,E0308
    /// # use vise::natives::VEHICLE;
    /// # fn slot(natives: vise::NativeInvoker<'_>, vehicle: vise::NativeHandle) -> vise::Result<u32> {
    /// natives.call(VEHICLE::_GET_VEHICLE_MOD_ITEM_SLOT, vehicle) // takes the item's hash
    /// # }
    /// ```
    ///
    /// Fails if VISE does not know the native, or if it returned fewer cells
    /// than its result takes; the error names the native. For a native the
    /// catalog has no signature for, see [`Native::with_signature`].
    pub fn call<S: Signature>(self, native: Native<S>, mut args: S::Args<'_>) -> Result<S::Ret> {
        let mut call = NativeCall::new();
        args.push_all(&mut call);
        // SAFETY: the arguments and the result are the signature's, which
        // `Native::with_signature`'s caller vouched for, and pointers among
        // them are borrowed for the call. The native has just returned when
        // `answered` runs.
        let result = unsafe {
            self.invoke_native(native, &mut call).and_then(|()| {
                S::answered(&mut args);
                call.result()
            })
        };
        result.map_err(|why| why.context(native.name()))
    }

    /// Calls a native by its hash alone, e.g. one from
    /// [`Host::resolve_native_name`], with whatever arguments and result the
    /// caller says it has. No [`OutArray`](crate::rage::OutArray) is filled in
    /// this way: that takes a signature.
    ///
    /// # Safety
    /// As for [`invoke_native`](Self::invoke_native), and `R` must be what
    /// the native returns.
    pub unsafe fn call_untyped<R: FromCells>(
        self,
        native: impl Into<NativeHash>,
        mut args: impl NativeArgs,
    ) -> Result<R> {
        let mut call = NativeCall::new();
        args.push_all(&mut call);
        // SAFETY: forwarded to the caller.
        unsafe {
            self.invoke_native(native, &mut call)?;
            call.result()
        }
    }

    /// Calls a native by its hash with `call`'s arguments; `call` then holds
    /// what it returned.
    ///
    /// # Safety
    /// The arguments must match the native's real signature for the loaded
    /// game build, and any pointer among them must be valid for what the
    /// native does with it. Natives trust what they are given, so a wrong
    /// signature can corrupt memory or crash the game.
    pub unsafe fn invoke_native(
        self,
        native: impl Into<NativeHash>,
        call: &mut NativeCall,
    ) -> Result<()> {
        let NativeHash(hash) = native.into();
        call.ctx.return_count = 0;
        self.host.try_with_raw(|api| {
            let invoke = api.invoke_native.ok_or(Error::NotSupported)?;
            // SAFETY: `ctx` is from the same table, `call.ctx` is a valid,
            // size-tagged context, and `self` is only there in a tick on
            // this thread; the rest is the caller's contract.
            Error::check(unsafe { invoke(api.ctx, hash, &mut call.ctx) })
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::undocumented_unsafe_blocks)] // every unsafe call targets the fake below

    use super::*;
    use crate::rage::{Array, ArrayError, OutArray};
    use crate::{NativeHandle, Out, sys};

    #[test]
    fn calls_natives_and_reads_what_they_return() {
        unsafe extern "C" fn invoke(
            _: *mut std::ffi::c_void,
            hash: u64,
            call: *mut sys::vise_native_ctx_v1,
        ) -> sys::vise_status_t {
            // Native 1 returns nothing, native 2 the number of its arguments.
            // Native 3 answers a list of one, or for 0 leaves the cell alone.
            static LIST: [u64; 6] = [0, 1 << 32 | 1, 4, 0x21, 0, 77];
            let call = unsafe { &mut *call };
            if hash == 2 {
                call.return_count = 1;
                call.returns[0] = u64::from(call.arg_count);
            }
            if hash == 3 && call.args[0] != 0 {
                unsafe { *(call.args[1] as *mut u64) = LIST.as_ptr() as u64 };
            }
            sys::VISE_OK
        }
        static SLOT: crate::host::HostSlot = crate::host::HostSlot::new("Test");
        let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        api.size = size_of::<sys::vise_host_api_v1>() as u32;
        api.invoke_native = Some(invoke);
        let host = unsafe { SLOT.open(std::ptr::NonNull::from(Box::leak(Box::new(api)))) };
        let natives = unsafe { NativeInvoker::new_unchecked(host) };
        assert_eq!(unsafe { natives.call_untyped(NativeHash(1), ()) }, Ok(()));
        assert!(unsafe { natives.call_untyped::<u32>(NativeHash(1), ()) }.is_err());
        assert_eq!(
            unsafe { natives.call_untyped(NativeHash(2), (1u32, 2u32)) },
            Ok(2u32)
        );

        const NOTHING: Native<fn() -> u32> =
            unsafe { Native::new("TEST::NOTHING", NativeHash(1)).with_signature() };
        const COUNT: Native<fn(u32, NativeHandle, Out<u64>) -> u32> =
            unsafe { Native::new("TEST::COUNT", NativeHash(2)).with_signature() };
        assert_eq!(
            natives.call(NOTHING, ()).unwrap_err().to_string(),
            "TEST::NOTHING: the native returned 0 result cells, not 1"
        );
        let handle = NativeHandle::default();
        assert_eq!(natives.call(COUNT, (1, handle, &mut 0)), Ok(4));

        const LIST: Native<fn(u32, Out<Array>)> =
            unsafe { Native::new("TEST::LIST", NativeHash(3)).with_signature() };
        let mut out = OutArray::new();
        natives.call(LIST, (1, &mut out)).unwrap();
        assert_eq!(out.hashes(), Ok(vec![77]));
        natives.call(LIST, (0, &mut out)).unwrap();
        assert_eq!(out.array().unwrap_err(), ArrayError::Null, "not the last");
        // Without the signature nothing says there is a list to copy.
        let mut out = OutArray::new();
        unsafe { natives.call_untyped::<()>(LIST, (1u32, &mut out)) }.unwrap();
        assert_eq!(out.hashes(), Err(ArrayError::NotAnswered));
    }
}
