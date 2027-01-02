//! A stand-in for the game, for testing code that calls natives (feature
//! `testing`).
//!
//! Turn the feature on under `[dev-dependencies]`, so that only tests have it.
//!
//! A [`FakeGame`] has a [`NativeInvoker`] like the one a tick is given. A test
//! says what the natives answer, runs the code, and looks at what it called:
//!
//! ```
//! use vise::natives::{ENTITY, PED, VEHICLE};
//! use vise::testing::FakeGame;
//! use vise::{NativeHandle, NativeInvoker, Ped, Vehicle};
//!
//! /// Takes a part off the vehicle `ped` is in.
//! fn take_off(natives: NativeInvoker<'_>, ped: Ped, part: u32) -> vise::Result<()> {
//!     match natives.call(PED::GET_VEHICLE_PED_IS_USING, (ped, false))? {
//!         Some(car) => natives.call(VEHICLE::_REMOVE_MOD_ITEM_FROM_VEHICLE, (car, part)),
//!         None => Ok(()),
//!     }
//! }
//!
//! let ped = Ped(NativeHandle { lo: 1, hi: 0 });
//! let car = Vehicle(NativeHandle { lo: 2, hi: 0 });
//! let game = FakeGame::new();
//! take_off(game.natives(), ped, 7)?;
//! assert_eq!(game.times_called(VEHICLE::_REMOVE_MOD_ITEM_FROM_VEHICLE, (car, 7)), 0);
//!
//! game.on(PED::GET_VEHICLE_PED_IS_USING, |(who, _)| (who == ped).then_some(car));
//! take_off(game.natives(), ped, 7)?;
//! assert_eq!(game.times_called(VEHICLE::_REMOVE_MOD_ITEM_FROM_VEHICLE, (car, 7)), 1);
//! # Ok::<(), vise::Error>(())
//! ```
//!
//! It knows nothing of the real game: whether a native does what a test has it
//! answer only shows there. It has no hooks, events or keys either, and its
//! [`Host`] fails at whatever else it is asked.

use crate::host::HostSlot;
use crate::rage::{Array, HEADER_BYTES};
use crate::{
    FromCells, Host, Native, NativeArgs, NativeCall, NativeHash, NativeInvoker, Out, ScriptPointer,
    Signature, sys,
};
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::ptr::NonNull;

/// Given a call's argument cells, the cells it returns.
type Answer<'t> = Box<dyn FnMut(&[u64]) -> NativeCall + 't>;

/// A game that answers natives as a test says; see the [module](self). What the
/// answers borrow (`'t`) has to be there before it.
pub struct FakeGame<'t> {
    host: Host,
    slot: &'static HostSlot,
    /// What the host's table points at, so neither moves.
    natives: Box<Natives<'t>>,
    _table: Box<sys::vise_host_api_v1>,
}

#[derive(Default)]
struct Natives<'t> {
    answers: RefCell<HashMap<NativeHash, Answer<'t>>>,
    /// Each with its argument cells.
    calls: RefCell<Vec<(NativeHash, Vec<u64>)>>,
    /// Of an answer, for the test to fail with.
    panic: RefCell<Option<Box<dyn Any + Send>>>,
}

impl Default for FakeGame<'_> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'t> FakeGame<'t> {
    /// One in which every native does nothing, and answers 0, false, no handle or
    /// no list.
    #[must_use]
    pub fn new() -> Self {
        let natives = Box::<Natives<'t>>::default();
        // SAFETY: every field is a nullable pointer or integer.
        let mut table: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        table.size = size_of::<sys::vise_host_api_v1>() as u32;
        table.ctx = std::ptr::from_ref(&*natives).cast_mut().cast();
        table.invoke_native = Some(invoke);
        let table = Box::new(table);
        // Leaked, as a `Host` may be kept anywhere.
        let slot: &'static HostSlot = Box::leak(Box::new(HostSlot::new("FakeGame")));
        // SAFETY: dropping this closes the slot before it frees the table.
        let host = unsafe { slot.open(NonNull::from(&*table)) };
        Self {
            host,
            slot,
            natives,
            _table: table,
        }
    }

    /// To call natives with, as in a tick.
    #[must_use]
    pub fn natives(&self) -> NativeInvoker<'_> {
        // SAFETY: there is no script thread to be on, and neither this nor the
        // result can be used on another thread.
        unsafe { NativeInvoker::new_unchecked(self.host) }
    }

    /// Has `native` answer with what `answer` returns from now on. It is given the
    /// arguments as a hook is: a tuple, even of one.
    pub fn on<S: Signature>(
        &self,
        native: Native<S>,
        mut answer: impl for<'c> FnMut(S::Given<'c>) -> S::Ret + 't,
    ) where
        S::Ret: NativeArgs,
    {
        let answer = move |args: &[u64]| {
            // SAFETY: the arguments of a call of this native, which lasts until
            // this returns; `Native::with_signature`'s caller vouched for `S`.
            let given = unsafe { S::Given::from_cells(&args[..<S::Given<'_>>::CELLS]) };
            let mut returned = NativeCall::new();
            answer(given).push_all(&mut returned);
            returned
        };
        let mut answers = self.natives.answers.borrow_mut();
        answers.insert(native.hash(), Box::new(answer));
    }

    /// How often `native` has been called with `args`, which are given as to
    /// [`NativeInvoker::call`]. A pointer is the same if its address is.
    pub fn times_called<S: Signature>(&self, native: Native<S>, mut args: S::Args<'_>) -> usize {
        let mut call = NativeCall::new();
        args.push_all(&mut call);
        let calls = self.natives.calls.borrow();
        let same = |(hash, cells): &&(NativeHash, Vec<u64>)| {
            *hash == native.hash() && cells == call.arg_cells()
        };
        calls.iter().filter(same).count()
    }
}

impl Drop for FakeGame<'_> {
    fn drop(&mut self) {
        self.slot.close();
        if let Some(why) = self.natives.panic.take() {
            if !std::thread::panicking() {
                resume_unwind(why);
            }
        }
    }
}

impl fmt::Debug for FakeGame<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeGame").finish_non_exhaustive()
    }
}

unsafe extern "C" fn invoke(
    ctx: *mut c_void,
    hash: u64,
    call: *mut sys::vise_native_ctx_v1,
) -> sys::vise_status_t {
    // SAFETY: `ctx` is the `Natives` of the `FakeGame` whose table this is in, on
    // whose thread this runs; `call` is a context for this call alone.
    let (natives, call) = unsafe { (&*ctx.cast::<Natives<'_>>(), &mut *call) };
    let hash = NativeHash(hash);
    let args = call.args[..call.arg_count as usize].to_vec();
    natives.calls.borrow_mut().push((hash, args.clone()));
    call.returns.fill(0);
    call.return_count = call.returns.len() as u32;
    if let Some(answer) = natives.answers.borrow_mut().get_mut(&hash) {
        // It can't unwind through VISE's table.
        match catch_unwind(AssertUnwindSafe(|| answer(&args))) {
            Ok(returned) => {
                let cells = returned.arg_cells();
                call.returns[..cells.len()].copy_from_slice(cells);
            }
            Err(why) => {
                *natives.panic.borrow_mut() = Some(why);
                return sys::VISE_ERR_INTERNAL;
            }
        }
    }
    sys::VISE_OK
}

impl ScriptPointer<'_, Out<Array>> {
    /// Answers a list of hashes, for a native of a [`FakeGame`]. Never in a hook: the
    /// game would free the list as one of its own.
    pub fn answer(self, hashes: &[u32]) {
        let count = hashes.len() as u64;
        let mut array = vec![0, count << 32 | count, 4, 0x21, 0];
        assert_eq!(array.len() * 8, HEADER_BYTES);
        array.extend(hashes.chunks(2).map(|pair| {
            let high = pair.get(1).copied().unwrap_or(0);
            u64::from(high) << 32 | u64::from(pair[0])
        }));
        // Leaked, as the game's lists outlive the call.
        let array: &'static [u64] = array.leak();
        // SAFETY: the caller's cell, which waits in this call.
        unsafe { (self.address() as *mut u64).write(array.as_ptr() as u64) };
    }
}

#[cfg(all(test, feature = "natives"))]
mod tests {
    use super::*;
    use crate::natives::{ENTITY, PED, PLAYER, VEHICLE};
    use crate::rage::OutArray;
    use crate::{NativeHandle, Ped, Vehicle};
    use std::cell::Cell;

    const DRIVER: Ped = Ped(NativeHandle { lo: 3, hi: 4 });
    const CAR: Vehicle = Vehicle(NativeHandle { lo: 1, hi: 2 });

    fn parts(game: &FakeGame<'_>) -> Vec<u32> {
        let mut out = OutArray::new();
        let on_car = VEHICLE::_GET_MOD_ITEMS_ON_VEHICLE;
        game.natives().call(on_car, (CAR, &mut out)).unwrap();
        out.hashes().unwrap()
    }

    #[test]
    fn natives_do_nothing_unless_told() {
        let game = FakeGame::new();
        let natives = game.natives();
        assert_eq!(natives.call(PLAYER::PLAYER_PED_ID, ()), Ok(None));
        assert_eq!(
            natives.call(ENTITY::DOES_ENTITY_EXIST, CAR.into()),
            Ok(false)
        );
        assert_eq!(parts(&game), []);
    }

    #[test]
    fn answers_go_by_the_arguments_and_can_change() {
        let is_in = Cell::new(false);
        let game = FakeGame::new();
        game.on(PED::GET_VEHICLE_PED_IS_USING, |(ped, _)| {
            (ped == DRIVER && is_in.get()).then_some(CAR)
        });
        let vehicle = || {
            let of = PED::GET_VEHICLE_PED_IS_USING;
            game.natives().call(of, (DRIVER, false)).unwrap()
        };
        assert_eq!(vehicle(), None);
        is_in.set(true);
        assert_eq!(vehicle(), Some(CAR));
        game.on(PED::GET_VEHICLE_PED_IS_USING, |_| None);
        assert_eq!(vehicle(), None);
    }

    #[test]
    fn lists_come_back_as_they_were() {
        let game = FakeGame::new();
        for list in [&[][..], &[1], &[1, 2], &[1, 2, 3]] {
            game.on(VEHICLE::_GET_MOD_ITEMS_ON_VEHICLE, |(_, out)| {
                out.answer(list);
            });
            assert_eq!(parts(&game), list);
        }
    }

    #[test]
    fn calls_are_counted_by_their_arguments() {
        let game = FakeGame::new();
        let slot = VEHICLE::_GET_CURRENT_MOD_ITEM_IN_SLOT_ON_VEHICLE;
        for part in [7, 8, 7] {
            game.natives().call(slot, (CAR, part)).unwrap();
        }
        assert_eq!(game.times_called(slot, (CAR, 7)), 2);
        assert_eq!(game.times_called(slot, (CAR, 9)), 0);
    }

    #[test]
    fn a_panic_in_an_answer_fails_the_test() {
        let test = || {
            let game = FakeGame::new();
            game.on(ENTITY::DOES_ENTITY_EXIST, |_| panic!("not this one"));
            let called = game.natives().call(ENTITY::DOES_ENTITY_EXIST, CAR.into());
            assert!(called.is_err());
        };
        let why = catch_unwind(test).unwrap_err();
        assert_eq!(why.downcast_ref(), Some(&"not this one"));
    }
}
