//! Natives, and the cells their arguments and results travel in.

use crate::{Error, Host, Result, Signature, Untyped, sys};
use std::fmt;
use std::marker::PhantomData;

#[cfg(doc)]
use crate::NativeInvoker;

/// A native's 64-bit hash, which the game and VISE know it by. It is not
/// the [`joaat`] of its name; [`Host::resolve_native_name`] looks it up.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NativeHash(pub u64);

/// `0x0E0FD900737C79F8`.
impl fmt::Display for NativeHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:016X}", self.0)
    }
}

impl fmt::Debug for NativeHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NativeHash({self})")
    }
}

/// A native: its name, its hash and, for hooks, where a game build keeps its
/// handler. `S` is its [`Signature`], or [`Untyped`] if that is not known.
///
/// [`natives`](crate::natives) has every native of VISE's catalog as one of
/// these. With a signature it can be called ([`NativeInvoker::call`]) and hooked
/// ([`native_hook!`](crate::native_hook)), the compiler checking every
/// argument. Without one, give it yours:
///
/// ```
/// use vise::{Native, NativeHash, Ped, Vehicle};
///
/// // SAFETY: a ped and a bool in, a vehicle or none out.
/// const VEHICLE_OF: Native<fn(Ped, bool) -> Option<Vehicle>> = unsafe {
///     Native::new("PED::GET_VEHICLE_PED_IS_USING", NativeHash(0xE5D1_5782_9F6B_52FE))
///         .with_signature()
/// };
/// ```
pub struct Native<S = Untyped> {
    name: &'static str,
    hash: NativeHash,
    handler: Option<(u64, &'static str)>,
    signature: PhantomData<S>,
}

impl Native {
    /// A native by its name (`NAMESPACE::NAME`, for messages) and hash.
    #[must_use]
    pub const fn new(name: &'static str, hash: NativeHash) -> Self {
        Self {
            name,
            hash,
            handler: None,
            signature: PhantomData,
        }
    }

    /// The same native with its handler's address, relative to the game
    /// image, in game build `build` (e.g. `1.0.2.1`). Hooks and
    /// [`Host::handler`] need it; calls do not.
    #[must_use]
    pub const fn with_handler(mut self, rva: u64, build: &'static str) -> Self {
        self.handler = Some((rva, build));
        self
    }
}

impl<S> Native<S> {
    /// `NAMESPACE::NAME`, e.g. `VEHICLE::_GET_MOD_ITEMS_FOR_SLOT`.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        self.name
    }

    #[must_use]
    pub const fn hash(&self) -> NativeHash {
        self.hash
    }

    /// The handler's address relative to the game's executable, in
    /// [`build`](Self::build).
    #[must_use]
    pub const fn handler_rva(&self) -> Option<u64> {
        match self.handler {
            Some((rva, _)) => Some(rva),
            None => None,
        }
    }

    /// The game build the handler address is for, e.g. `1.0.2.1`.
    #[must_use]
    pub const fn build(&self) -> Option<&'static str> {
        match self.handler {
            Some((_, build)) => Some(build),
            None => None,
        }
    }

    /// The same native with signature `T` in place of any it has, usually given
    /// by the type it is stored as; see [`Native`].
    ///
    /// # Safety
    /// This is where a signature is vouched for: nothing after it is
    /// `unsafe`. The hash, and the handler address if there is one, must be
    /// this native's, `T` must be everything it takes and what it returns in
    /// the game builds it is used in, and with any arguments of those types it
    /// must not corrupt memory. If it does with some, keep the result private to
    /// code that never passes those.
    ///
    /// The game's lists are read where the signature says they are, with no
    /// further check: an [`In<Array>`](crate::rage::Array) must be null or an
    /// array that is there for the whole call, and after the native ran, an
    /// [`Out<Array>`](crate::rage::Array) must hold null or an array.
    #[must_use]
    pub const unsafe fn with_signature<T: Signature>(self) -> Native<T> {
        Native {
            name: self.name,
            hash: self.hash,
            handler: self.handler,
            signature: PhantomData,
        }
    }

    /// The same native without its signature, e.g. for a list of natives.
    /// Works on one without a signature too, as the catalog may have one for
    /// it some day.
    #[must_use]
    pub const fn untyped(self) -> Native {
        Native {
            name: self.name,
            hash: self.hash,
            handler: self.handler,
            signature: PhantomData,
        }
    }
}

// By hand, as a derive would ask the same of `S`.
impl<S> Clone for Native<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S> Copy for Native<S> {}

impl<S> PartialEq for Native<S> {
    fn eq(&self, other: &Self) -> bool {
        (self.name, self.hash, self.handler) == (other.name, other.hash, other.handler)
    }
}

impl<S> Eq for Native<S> {}

impl<S> fmt::Debug for Native<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Native({} {}", self.name, self.hash)?;
        if let Some((rva, build)) = self.handler {
            write!(f, " at {rva:#x} in {build}")?;
        }
        f.write_str(")")
    }
}

impl<S> From<Native<S>> for NativeHash {
    fn from(native: Native<S>) -> Self {
        native.hash
    }
}

/// A 16-byte handle, two script cells wide. An entity's has a type of its own:
/// [`Ped`], [`Vehicle`], or [`Entity`] for any of them. This is for the other
/// things natives name with one, e.g. a ped group or a script thread.
///
/// All zero is no handle. Where a native may take or return that, its signature
/// has an `Option`, e.g. `Option<Ped>`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct NativeHandle {
    pub lo: u64,
    pub hi: u64,
}

impl NativeHandle {
    /// Whether it is all zero, so no handle. One that isn't may still be of an
    /// entity that is gone, which `ENTITY::DOES_ENTITY_EXIST` tells.
    #[must_use]
    pub const fn is_null(self) -> bool {
        self.lo == 0 && self.hi == 0
    }
}

macro_rules! entities {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[repr(transparent)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub struct $name(pub NativeHandle);

        impl NativeArg for $name {
            fn push_to(&mut self, call: &mut NativeCall) {
                call.push_handle(self.0);
            }
        }

        impl NativeArg for Option<$name> {
            fn push_to(&mut self, call: &mut NativeCall) {
                self.map(|entity| entity.0).push_to(call);
            }
        }

        impl FromCells for $name {
            const CELLS: usize = NativeHandle::CELLS;
            unsafe fn from_cells(cells: &[u64]) -> Self {
                // SAFETY: any cells do.
                Self(unsafe { NativeHandle::from_cells(cells) })
            }
        }

        impl FromCells for Option<$name> {
            const CELLS: usize = NativeHandle::CELLS;
            unsafe fn from_cells(cells: &[u64]) -> Self {
                // SAFETY: any cells do.
                unsafe { Option::<NativeHandle>::from_cells(cells) }.map($name)
            }
        }
    )*};
}

entities! {
    /// Anything that is somewhere in the world: a ped, a vehicle or an object. Of
    /// a [`Ped`] or a [`Vehicle`], `into()` makes one:
    ///
    /// ```no_run
    /// use vise::natives::ENTITY;
    /// use vise::{NativeInvoker, Ped};
    ///
    /// fn is_there(natives: NativeInvoker<'_>, ped: Ped) -> vise::Result<bool> {
    ///     natives.call(ENTITY::DOES_ENTITY_EXIST, ped.into())
    /// }
    /// ```
    Entity,
    /// A person or an animal. Where a native takes one, nothing else will do:
    ///
    /// ```compile_fail,E0308
    /// # use vise::natives::PED;
    /// # fn of(natives: vise::NativeInvoker<'_>, vehicle: vise::Vehicle) -> vise::Result<()> {
    /// natives.call(PED::GET_VEHICLE_PED_IS_USING, (vehicle, false))?; // takes a ped
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// Of an [`Entity`] known to be a ped, `Ped(entity.0)` makes one.
    Ped,
    /// A car, a boat, a plane or anything else to get into. Of an [`Entity`] known
    /// to be a vehicle, `Vehicle(entity.0)` makes one.
    Vehicle,
}

impl From<Ped> for Entity {
    fn from(ped: Ped) -> Self {
        Self(ped.0)
    }
}

impl From<Vehicle> for Entity {
    fn from(vehicle: Vehicle) -> Self {
        Self(vehicle.0)
    }
}

/// Argument and return cells for one native call. Mirrors `vise::NativeCall`
/// from the C++ SDK: every value takes one 8-byte cell, handles take two.
///
/// Usually built for you by [`NativeInvoker::call`]; use it with
/// [`NativeInvoker::invoke_native`] for a native whose arguments are easier to push
/// one by one.
#[derive(Debug, Clone)]
pub struct NativeCall {
    pub(crate) ctx: sys::vise_native_ctx_v1,
}

impl Default for NativeCall {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeCall {
    #[must_use]
    pub fn new() -> Self {
        Self {
            ctx: sys::vise_native_ctx_v1::default(),
        }
    }

    /// Adds one argument cell.
    ///
    /// # Panics
    /// When all 32 cells are full: no native takes that many, so it is a bug
    /// in the call, not a runtime condition.
    pub fn push_u64(&mut self, value: u64) -> &mut Self {
        let n = self.ctx.arg_count as usize;
        assert!(
            n < sys::VISE_NATIVE_MAX_ARGS,
            "native call has more than {} argument cells",
            sys::VISE_NATIVE_MAX_ARGS
        );
        self.ctx.args[n] = value;
        self.ctx.arg_count += 1;
        self
    }

    /// Adds any [`NativeArg`].
    pub fn push(&mut self, mut arg: impl NativeArg) -> &mut Self {
        arg.push_to(self);
        self
    }

    pub fn push_u32(&mut self, value: u32) -> &mut Self {
        self.push_u64(u64::from(value))
    }

    /// Zero-extended through `u32`, as the C++ SDK does.
    pub fn push_i32(&mut self, value: i32) -> &mut Self {
        self.push_u64(u64::from(value as u32))
    }

    pub fn push_bool(&mut self, value: bool) -> &mut Self {
        self.push_u64(u64::from(value))
    }

    pub fn push_f32(&mut self, value: f32) -> &mut Self {
        self.push_u64(u64::from(value.to_bits()))
    }

    pub fn push_handle(&mut self, handle: NativeHandle) -> &mut Self {
        self.push_u64(handle.lo).push_u64(handle.hi)
    }

    /// A pointer argument. Only the address is kept, here and when a `&T` or
    /// `&mut T` goes through [`push`](Self::push): the target must outlive
    /// the call this is used for. Prefer [`NativeInvoker::call`] with a `&mut T` (or
    /// `&T`), which keeps the target borrowed until the native has returned.
    pub fn push_ptr<T>(&mut self, ptr: *const T) -> &mut Self {
        self.push_u64(ptr as usize as u64)
    }

    /// The argument cells pushed so far.
    pub(crate) fn arg_cells(&self) -> &[u64] {
        &self.ctx.args[..(self.ctx.arg_count as usize).min(sys::VISE_NATIVE_MAX_ARGS)]
    }

    /// The cells the native returned (at most four), once it has been
    /// called.
    #[must_use]
    pub fn returns(&self) -> &[u64] {
        &self.ctx.returns[..(self.ctx.return_count as usize).min(sys::VISE_NATIVE_MAX_RETURNS)]
    }

    /// What the native returned, read as `R` from the first cells; an error
    /// if it returned fewer than `R` takes.
    ///
    /// # Safety
    /// `R` must be what the native returns.
    pub unsafe fn result<R: FromCells>(&self) -> Result<R> {
        const {
            assert!(
                R::CELLS <= sys::VISE_NATIVE_MAX_RETURNS,
                "more cells than VISE returns from a native"
            )
        };
        let returned = self.returns();
        let Some(cells) = returned.get(..R::CELLS) else {
            return Err(Error::msg(format!(
                "the native returned {} result cells, not {}",
                returned.len(),
                R::CELLS
            )));
        };
        // SAFETY: the caller's contract.
        Ok(unsafe { R::from_cells(cells) })
    }
}

/// A value that goes into native argument cells.
///
/// Implemented for `u32`, `i32`, `u64`, `bool`, `f32`, [`Ped`], [`Vehicle`],
/// [`Entity`] and [`NativeHandle`] (or an `Option` of one; two cells), `&CStr` (a
/// pointer to the NUL-terminated text) and `&T` / `&mut T` (a pointer to `T`, for
/// in and out parameters; the borrow lasts for the whole call).
pub trait NativeArg {
    fn push_to(&mut self, call: &mut NativeCall);
}

macro_rules! cell_args {
    ($($ty:ty => $push:ident),* $(,)?) => {$(
        impl NativeArg for $ty {
            fn push_to(&mut self, call: &mut NativeCall) {
                call.$push(*self);
            }
        }
    )*};
}

cell_args! {
    u64 => push_u64,
    u32 => push_u32,
    i32 => push_i32,
    bool => push_bool,
    f32 => push_f32,
    NativeHandle => push_handle,
}

impl NativeArg for Option<NativeHandle> {
    fn push_to(&mut self, call: &mut NativeCall) {
        call.push_handle(self.unwrap_or_default());
    }
}

impl<T> NativeArg for &T {
    fn push_to(&mut self, call: &mut NativeCall) {
        call.push_ptr(std::ptr::from_ref(*self));
    }
}

impl<T> NativeArg for &mut T {
    fn push_to(&mut self, call: &mut NativeCall) {
        call.push_ptr(std::ptr::from_mut(*self).cast_const());
    }
}

impl NativeArg for &std::ffi::CStr {
    fn push_to(&mut self, call: &mut NativeCall) {
        call.push_ptr(self.as_ptr());
    }
}

/// A native's whole argument list: `()`, one [`NativeArg`], or a tuple of
/// them, e.g. `(vehicle, slot, &mut out)`.
pub trait NativeArgs {
    fn push_all(&mut self, call: &mut NativeCall);
}

impl<A: NativeArg> NativeArgs for A {
    fn push_all(&mut self, call: &mut NativeCall) {
        self.push_to(call);
    }
}

macro_rules! tuple_args {
    ($($name:ident)*) => {
        impl<$($name: NativeArg),*> NativeArgs for ($($name,)*) {
            #[allow(non_snake_case, unused_variables)]
            fn push_all(&mut self, call: &mut NativeCall) {
                let ($($name,)*) = self;
                $(NativeArg::push_to($name, call);)*
            }
        }
    };
}

tuple_args!();
tuple_args!(A);
tuple_args!(A B);
tuple_args!(A B C);
tuple_args!(A B C D);
tuple_args!(A B C D E);
tuple_args!(A B C D E F);
tuple_args!(A B C D E F G);
tuple_args!(A B C D E F G H);
tuple_args!(A B C D E F G H I);
tuple_args!(A B C D E F G H I J);
tuple_args!(A B C D E F G H I J K);
tuple_args!(A B C D E F G H I J K L);

/// A value read from native cells: what a native returned, or an argument of
/// a hooked one.
///
/// Implemented for `()`, `u64`, `u32`, `i32`, `f32`, `bool`, [`Ped`], [`Vehicle`],
/// [`Entity`] and [`NativeHandle`] (or an `Option` of one; two cells), the pointers
/// a hook is given ([`ScriptPointer`](crate::ScriptPointer),
/// [`LiveArray`](crate::rage::LiveArray)) and tuples of them.
pub trait FromCells: Sized {
    /// How many cells it takes.
    const CELLS: usize;
    /// Reads it from exactly [`CELLS`](Self::CELLS) cells.
    ///
    /// # Safety
    /// The cells must hold a `Self` as the game passes one. For plain values
    /// any cells do; a pointer such as [`ScriptPointer`](crate::ScriptPointer) must really
    /// be one, for as long as the result is used.
    unsafe fn from_cells(cells: &[u64]) -> Self;
}

impl FromCells for u64 {
    const CELLS: usize = 1;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        cells[0]
    }
}

impl FromCells for u32 {
    const CELLS: usize = 1;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        cells[0] as u32
    }
}

impl FromCells for i32 {
    const CELLS: usize = 1;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        cells[0] as u32 as i32
    }
}

impl FromCells for f32 {
    const CELLS: usize = 1;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        f32::from_bits(cells[0] as u32)
    }
}

/// Only the low byte: a handler stores a bool with one byte (`setcc`), and
/// may leave the rest of the result cell as it was.
impl FromCells for bool {
    const CELLS: usize = 1;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        cells[0] as u8 != 0
    }
}

impl FromCells for NativeHandle {
    const CELLS: usize = 2;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        Self {
            lo: cells[0],
            hi: cells[1],
        }
    }
}

impl FromCells for Option<NativeHandle> {
    const CELLS: usize = NativeHandle::CELLS;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        // SAFETY: any cells do.
        let handle = unsafe { NativeHandle::from_cells(cells) };
        (!handle.is_null()).then_some(handle)
    }
}

macro_rules! tuple_cells {
    ($($name:ident)*) => {
        impl<$($name: FromCells),*> FromCells for ($($name,)*) {
            const CELLS: usize = 0 $(+ $name::CELLS)*;
            #[allow(unused_variables, unused_mut, unused_assignments, clippy::unused_unit)]
            unsafe fn from_cells(cells: &[u64]) -> Self {
                let mut at = 0;
                ($({
                    // SAFETY: the caller's contract, for this part of it.
                    let value = unsafe { $name::from_cells(&cells[at..at + $name::CELLS]) };
                    at += $name::CELLS;
                    value
                },)*)
            }
        }
    };
}

tuple_cells!();
tuple_cells!(A);
tuple_cells!(A B);
tuple_cells!(A B C);
tuple_cells!(A B C D);
tuple_cells!(A B C D E);
tuple_cells!(A B C D E F);
tuple_cells!(A B C D E F G);
tuple_cells!(A B C D E F G H);
tuple_cells!(A B C D E F G H I);
tuple_cells!(A B C D E F G H I J);
tuple_cells!(A B C D E F G H I J K);
tuple_cells!(A B C D E F G H I J K L);

impl Host {
    /// Looks up a native's hash by its canonical name, e.g.
    /// `"VEHICLE::_GET_MOD_ITEMS_ON_VEHICLE"`.
    pub fn resolve_native_name(&self, name: &str) -> Result<NativeHash> {
        self.try_with_raw(|api| {
            let resolve = api.resolve_native_name.ok_or(Error::NotSupported)?;
            let mut hash = 0;
            // SAFETY: `ctx` is from the same table, the view borrows `name`,
            // and `hash` is a valid out-pointer.
            Error::check(unsafe {
                resolve(api.ctx, sys::vise_str_view_t::from_str(name), &mut hash)
            })?;
            Ok(NativeHash(hash))
        })
    }
}

/// Jenkins one-at-a-time hash of the lowercased input (RAGE `joaat`), the
/// 32-bit hash GTA VI uses for item, slot, category and preset names.
#[must_use]
pub const fn joaat(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut hash: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        hash = hash.wrapping_add(bytes[i].to_ascii_lowercase() as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
        i += 1;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::undocumented_unsafe_blocks)] // plain values: any cells do

    use super::*;

    #[test]
    fn joaat_matches_known_hashes() {
        // Slot hashes listed in VISE's player-swap-and-mods-1.0.2.1 research.
        assert_eq!(joaat("CHASSIS"), 0xD418625E);
        assert_eq!(joaat("roof"), 0xBC96A7E5);
        assert_eq!(joaat("PAINT1_COLOUR"), 0xFDB508CB);
        assert_eq!(joaat("player_jason"), 0x072B3FF4);
    }

    #[test]
    fn packs_cells_like_the_cpp_sdk() {
        let mut call = NativeCall::new();
        call.push_handle(NativeHandle { lo: 1, hi: 2 })
            .push_i32(-1)
            .push_bool(true)
            .push_f32(1.5);
        assert_eq!(call.ctx.arg_count, 5);
        assert_eq!(&call.ctx.args[..5], &[1, 2, 0xFFFF_FFFF, 1, 0x3FC0_0000]);
    }

    #[test]
    fn a_missing_handle_is_all_zero() {
        let handle = NativeHandle { lo: 0, hi: 2 };
        let args = (
            None::<NativeHandle>,
            Some(handle),
            None::<Ped>,
            Some(Vehicle(handle)),
        );
        let mut call = NativeCall::new();
        { args }.push_all(&mut call);
        assert_eq!(call.arg_cells(), [0, 0, 0, 2, 0, 0, 0, 2]);
        type Read = (
            Option<NativeHandle>,
            Option<NativeHandle>,
            Option<Ped>,
            Option<Vehicle>,
        );
        assert_eq!(unsafe { Read::from_cells(call.arg_cells()) }, args);
    }

    #[test]
    fn packs_tuples_and_pointers() {
        let mut out = [0u64; 2];
        let out_addr = out.as_ptr() as u64;
        let text = c"hi";
        let mut call = NativeCall::new();
        (NativeHandle { lo: 3, hi: 4 }, 7u32, &mut out, text).push_all(&mut call);
        assert_eq!(call.ctx.arg_count, 5);
        assert_eq!(
            &call.ctx.args[..5],
            &[3, 4, 7, out_addr, text.as_ptr() as u64]
        );
        let mut one = NativeCall::new();
        9u32.push_all(&mut one);
        ().push_all(&mut one);
        assert_eq!(&one.ctx.args[..one.ctx.arg_count as usize], &[9]);
    }

    #[test]
    fn reads_cells_back() {
        let cells = [3, 4, 0xFFFF_FFFF, 0x1_0000_0100, 0x3FC0_0000, 9];
        let (handle, int, flag, float, rest) =
            unsafe { <(NativeHandle, i32, bool, f32, u64)>::from_cells(&cells) };
        assert_eq!(handle, NativeHandle { lo: 3, hi: 4 });
        assert_eq!(int, -1);
        assert!(!flag, "only the low byte counts");
        assert_eq!(float, 1.5);
        assert_eq!(rest, 9);
        assert_eq!(<(NativeHandle, i32, bool, f32, u64)>::CELLS, 6);
        assert_eq!(<()>::CELLS, 0);
        assert_eq!(unsafe { <(u32,)>::from_cells(&[0x1_0000_0007]) }, (7,));
    }

    #[test]
    #[should_panic(expected = "more than 32 argument cells")]
    fn overflow_is_a_bug() {
        let mut call = NativeCall::new();
        for _ in 0..33 {
            call.push_u64(0);
        }
    }

    #[test]
    fn reads_results() {
        let mut call = NativeCall::new();
        call.ctx.return_count = 2;
        call.ctx.returns = [7, 8, 9, 10];
        assert_eq!(call.returns(), [7, 8]);
        let handle = NativeHandle { lo: 7, hi: 8 };
        assert_eq!(unsafe { call.result() }, Ok(handle));
        assert_eq!(unsafe { call.result() }, Ok(()));
        let short = unsafe { call.result::<(NativeHandle, u32)>() }.unwrap_err();
        assert_eq!(
            short.to_string(),
            "the native returned 2 result cells, not 3"
        );
        // As a hook reads it: only the low byte of a bool counts.
        call.ctx.returns[0] = 0x100;
        assert_eq!(unsafe { call.result() }, Ok(false));
        call.ctx.returns[0] = u64::from(2.5f32.to_bits());
        assert_eq!(unsafe { call.result() }, Ok(2.5f32));
        // More than the host may write is not read.
        call.ctx.return_count = 100;
        assert_eq!(call.returns().len(), 4);
    }

    #[test]
    fn hashes_print_as_the_catalog_writes_them() {
        let hash = NativeHash(0x0E0F_D900_737C_79F8);
        assert_eq!(hash.to_string(), "0x0E0FD900737C79F8");
        assert_eq!(format!("{hash:?}"), "NativeHash(0x0E0FD900737C79F8)");
    }
}
