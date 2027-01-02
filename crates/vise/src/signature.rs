//! Native signatures as types: what a native takes and returns, carried by
//! [`Native<S>`] so that calls and hooks are checked against it.

use crate::{Entity, FromCells, NativeArg, NativeArgs, NativeCall, NativeHandle, Ped, Vehicle};
use std::convert::Infallible;
use std::ffi::CStr;
use std::fmt;
use std::marker::PhantomData;

#[cfg(doc)]
use crate::{HandlerFn, HookedCall, Native, NativeInvoker};

/// Marks a [`Native`] whose signature is not known. It can't be hooked
/// or called until it is given one with [`Native::with_signature`];
/// [`NativeInvoker::call_untyped`] calls it anyway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Untyped {}

mod sealed {
    pub trait Sealed {}
}

/// A native's signature, written as a function type of [`Param`]s:
/// `fn(Vehicle, u32) -> bool`. Up to 12 parameters.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a native signature",
    label = "this native has no usable signature",
    note = "a signature is a function type such as `fn(Vehicle, u32) -> bool`",
    note = "if the catalog gives the native none, add it with `Native::with_signature`"
)]
pub trait Signature: sealed::Sealed + Copy + 'static {
    /// What a caller passes: nothing, the one argument itself, or a tuple.
    type Args<'a>: NativeArgs;
    /// What a hook is given in a call `'c`: a tuple, even of one.
    type Given<'c>: FromCells + NativeArgs;
    /// What the native returns.
    type Ret: FromCells;

    /// [`Param::answered`] for each argument.
    ///
    /// # Safety
    /// As there.
    #[doc(hidden)]
    unsafe fn answered(args: &mut Self::Args<'_>);
}

/// The type of one parameter in a [`Signature`].
///
/// Plain values (`u32`, `i32`, `u64`, `f32`, `bool`, and [`Ped`], [`Vehicle`],
/// [`Entity`] and [`NativeHandle`] or an `Option` of one) stand for themselves. A
/// pointer's type only names it, and callers and hooks have one each that can't
/// outlive what it points at:
///
/// | parameter | a caller passes | a hook is given |
/// |---|---|---|
/// | [`In<T>`](In) | `&T` | [`ScriptPointer`] |
/// | [`Out<T>`](Out) | `&mut T` | [`ScriptPointer`] |
/// | [`In<Array>`](crate::rage::Array) | [`LiveArray`](crate::rage::LiveArray) | [`LiveArray`](crate::rage::LiveArray) |
/// | [`Out<Array>`](crate::rage::Array) | `&mut` [`OutArray`](crate::rage::OutArray) | [`ScriptPointer`] |
pub trait Param: 'static {
    /// What a caller passes for it.
    type Arg<'a>: NativeArg;
    /// What a hook is given for it, for the call `'c`.
    type Given<'c>: FromCells + NativeArg;

    /// Runs as soon as the native has returned, for an argument that keeps
    /// what the native answered. Does nothing by default.
    ///
    /// # Safety
    /// A native must just have returned that had `arg` for a parameter of
    /// this type, with no game code run since.
    unsafe fn answered(arg: &mut Self::Arg<'_>) {
        let _ = arg;
    }
}

macro_rules! plain_params {
    ($($ty:ty),*) => {$(
        impl Param for $ty {
            type Arg<'a> = Self;
            type Given<'c> = Self;
        }
    )*};
}

plain_params!(u32, i32, u64, f32, bool);
plain_params!(NativeHandle, Entity, Ped, Vehicle);
plain_params!(
    Option<NativeHandle>,
    Option<Entity>,
    Option<Ped>,
    Option<Vehicle>
);

/// A pointer the native reads a `T` from. Callers pass `&T`; `In<CStr>` is
/// text, passed as a `&CStr`, and [`In<Array>`](crate::rage::Array) one of the
/// game's lists.
#[derive(Debug)]
pub struct In<T: ?Sized>(PhantomData<fn(&T)>, Infallible);

/// A pointer the native writes a `T` to. Callers pass `&mut T`;
/// [`Out<Array>`](crate::rage::Array) is for a list it answers.
#[derive(Debug)]
pub struct Out<T: ?Sized>(PhantomData<fn(&T)>, Infallible);

/// The pointer a script passed for a parameter `P`, as a hook of the native is
/// given it. The script waits in the call `'c`, so what this points at is
/// there until the call ends; it can't be kept longer, or sent to another
/// thread. It can be passed on as it is ([`HookedCall::ask`]).
///
/// The one for an [`Out<Array>`](crate::rage::Array) has a [`list`](ScriptPointer::list).
pub struct ScriptPointer<'c, P>(u64, PhantomData<(&'c (), *const (), fn() -> P)>);

impl<P> ScriptPointer<'_, P> {
    /// The address the script passed; it may be 0.
    #[must_use]
    pub const fn address(self) -> u64 {
        self.0
    }

    /// The pointer `address`, e.g. to a field of a struct a script passed.
    ///
    /// # Safety
    /// It must point at what `P` says, or be 0, for as long as the result is
    /// used, and natives must be able to use it as they use a script's. A cell
    /// for a list ([`Out<Array>`](crate::rage::Array)) must hold null or an
    /// array that is there, each time [`HookedCall::forward`] has run.
    #[must_use]
    pub const unsafe fn from_address(address: u64) -> Self {
        Self(address, PhantomData)
    }
}

impl<P> Clone for ScriptPointer<'_, P> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<P> Copy for ScriptPointer<'_, P> {}

impl<P> fmt::Debug for ScriptPointer<'_, P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ScriptPointer({:#x})", self.0)
    }
}

impl<P> FromCells for ScriptPointer<'_, P> {
    const CELLS: usize = 1;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        Self(cells[0], PhantomData)
    }
}

impl<P> NativeArg for ScriptPointer<'_, P> {
    fn push_to(&mut self, call: &mut NativeCall) {
        call.push_u64(self.0);
    }
}

impl<T: 'static> Param for In<T> {
    type Arg<'a> = &'a T;
    type Given<'c> = ScriptPointer<'c, Self>;
}

impl Param for In<CStr> {
    type Arg<'a> = &'a CStr;
    type Given<'c> = ScriptPointer<'c, Self>;
}

impl<T: 'static> Param for Out<T> {
    type Arg<'a> = &'a mut T;
    type Given<'c> = ScriptPointer<'c, Self>;
}

macro_rules! signature {
    ($($name:ident)* => |$life:lifetime| $args:ty, $given:pat) => {
        impl<R, $($name),*> sealed::Sealed for fn($($name),*) -> R {}

        impl<R: FromCells + 'static, $($name: Param),*> Signature for fn($($name),*) -> R {
            type Args<$life> = $args;
            type Given<$life> = ($($name::Given<$life>,)*);
            type Ret = R;

            #[allow(non_snake_case)]
            unsafe fn answered($given: &mut Self::Args<'_>) {
                // SAFETY: the caller's contract, for each argument.
                $(unsafe { $name::answered($name) };)*
            }
        }
    };
    ($($name:ident)*) => {
        signature!($($name)* => |'a| ($($name::Arg<'a>,)*), ($($name,)*));
    };
}

signature!(=> |'a| (), ());
signature!(A => |'a| A::Arg<'a>, A);
signature!(A B);
signature!(A B C);
signature!(A B C D);
signature!(A B C D E);
signature!(A B C D E F);
signature!(A B C D E F G);
signature!(A B C D E F G H);
signature!(A B C D E F G H I);
signature!(A B C D E F G H I J);
signature!(A B C D E F G H I J K);
signature!(A B C D E F G H I J K L);
