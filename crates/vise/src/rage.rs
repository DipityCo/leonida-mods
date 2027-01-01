//! GTA VI (RAGE 9) game data for VISE plugins: the managed script arrays
//! that `scrArray**` natives return, read and rewritten in place, and the
//! stat IDs the `STAT_ID_*` natives take.
//!
//! In a native's [`Signature`], [`In<Array>`](Array) is a `scrArray*` it reads,
//! e.g. a filter, and [`Out<Array>`](Array) a `scrArray**`, the cell it stores its
//! answer's address in: `fn(NativeHandle, u32, In<Array>, Out<Array>)`.
//!
//! - A caller passes a `&mut` [`OutArray`] for the cell, and finds a copy of
//!   the list in it, made as the native returned.
//! - A hook is given the script's own: a [`LiveArray`] to read, or to rewrite
//!   within its own elements, and the cell, whose [`list`](ScriptPointer::list) is
//!   one too.
//!
//! The game frees its lists in its own time, so a [`LiveArray`] can't be kept
//! longer than the list is sure to be there: a script's argument until the
//! hooked call ends, and an answered list until more of the game's code runs.
//! Until then it is read as it is, with no check but that its header looks like
//! one. An address found some other way is another matter: see
//! [`ArrayCopy::read`], which asks the system what is there first.
//!
//! Header layout in 1.0.2.1:
//!
//! | qword   | meaning                                  |
//! |---------|------------------------------------------|
//! | `q[0]`  | the array's class                        |
//! | `q[1]`  | low 32: count, high 32: capacity         |
//! | `q[2]`  | element size in bytes, 4 for hashes      |
//! | `q[3]`  | flags, `0x21` for a car's parts          |
//! | `q[4]`  | the elements' class                      |
//!
//! Elements are packed from +0x28. VISE's trainer reads `q[2]` as the count for
//! entity arrays; for hash arrays that is wrong (it is 4 for every list), so
//! the count comes from `q[1]`. VISE's core reads script arrays the same way
//! (`core/include/vise/text_messages.hpp` in VISE 1.1.0: length at +0x08,
//! capacity at +0x0C, element size at +0x10, elements at +0x28), which
//! settles that the low half is the count. A count above the capacity is
//! still rejected as a misread.

#[cfg(feature = "natives")]
use crate::natives::STATS;
use crate::{
    Error, FromCells, HookedCall, In, NativeArg, NativeCall, Out, Param, ScriptPointer, Signature,
    memory,
};
use std::convert::Infallible;
use std::fmt;
use std::marker::PhantomData;

pub const HEADER_BYTES: usize = 0x28;
/// Larger counts are treated as a misread header.
pub const MAX_ELEMENTS: usize = 8192;

/// Why an array could not be read or rewritten. Becomes a [`crate::Error`]
/// with `?`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArrayError {
    /// The native left the out-pointer null: usually an empty result.
    Null,
    /// No native has answered into this cell yet: the hook has not run the
    /// game's handler ([`HookedCall::forward`]), or the [`OutArray`] was in no call
    /// of a native with a signature.
    NotAnswered,
    /// The hook has run a native since ([`HookedCall::ask`],
    /// [`HookedCall::call`]), so the game may have freed the list. Read it
    /// before, or [`forward`](HookedCall::forward) the call again.
    Outdated,
    /// The pointer or the elements it claims are not readable memory.
    Unreadable {
        address: u64,
        wanted: usize,
        readable: usize,
    },
    /// The header does not look like the layout above.
    BadHeader {
        address: u64,
        header: [u64; 5],
        why: &'static str,
    },
    /// Not elements of the size asked for.
    ElementSize { address: u64, size: usize },
    /// More items to write than the array has room for.
    TooLong {
        address: u64,
        items: usize,
        room: usize,
    },
    /// A write outside the array's elements.
    OutOfBounds {
        address: u64,
        offset: usize,
        elements: usize,
    },
    /// The array is not in writable memory.
    NotWritable { address: u64 },
}

impl fmt::Display for ArrayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("no array (null pointer)"),
            Self::NotAnswered => f.write_str("no array yet (the native has not answered)"),
            Self::Outdated => f.write_str("no array any more (a native has run since)"),
            Self::Unreadable {
                address,
                wanted,
                readable,
            } => write!(
                f,
                "array @{address:#x} unreadable: wanted {wanted} bytes, {readable} readable"
            ),
            Self::BadHeader {
                address,
                header,
                why,
            } => write!(
                f,
                "array @{address:#x} has an unexpected header ({why}): [{}]",
                header.map(|q| format!("{q:#x}")).join(", ")
            ),
            Self::ElementSize { address, size } => {
                write!(f, "array @{address:#x} has {size}-byte elements")
            }
            Self::TooLong {
                address,
                items,
                room,
            } => write!(
                f,
                "array @{address:#x} has room for {room} entries, not {items}"
            ),
            Self::OutOfBounds {
                address,
                offset,
                elements,
            } => write!(
                f,
                "byte {offset} is outside the {elements} bytes of array @{address:#x}"
            ),
            Self::NotWritable { address } => write!(f, "array @{address:#x} is not writable"),
        }
    }
}

impl std::error::Error for ArrayError {}

impl From<ArrayError> for Error {
    fn from(err: ArrayError) -> Self {
        Self::msg(err)
    }
}

/// A copy of one of the game's arrays, to keep for as long as you like: nothing
/// the game does to its own changes it.
#[derive(Debug, Clone)]
pub struct ArrayCopy {
    /// Where it was read from.
    pub address: u64,
    pub header: [u64; 5],
    pub count: usize,
    pub capacity: usize,
    pub element_size: usize,
    /// `count * element_size` bytes following the header.
    pub data: Vec<u8>,
}

impl ArrayCopy {
    /// Copies the array at `address`, if that memory is readable and the
    /// header is plausible. For an address found by research, which may be
    /// anything; [`LiveArray::read`] copies an array known to be there.
    ///
    /// # Safety
    /// As for [`memory::read_bytes`]: nothing may free or write the memory
    /// there while this runs. Anything else at `address` is an error, or
    /// comes out as nonsense.
    pub unsafe fn read(address: u64) -> Result<ArrayCopy, ArrayError> {
        if address == 0 {
            return Err(ArrayError::Null);
        }
        let unreadable = |wanted, readable| ArrayError::Unreadable {
            address,
            wanted,
            readable,
        };
        let addr = plausible(address).ok_or_else(|| unreadable(HEADER_BYTES, 0))?;
        let readable = memory::readable_len(addr, HEADER_BYTES);
        if readable < HEADER_BYTES {
            return Err(unreadable(HEADER_BYTES, readable));
        }
        // SAFETY: `readable_len` confirmed these bytes are mapped and readable;
        // that they stay so is the caller's contract.
        let layout = unsafe { Layout::at(address) }?;
        let total = HEADER_BYTES + layout.data_bytes();
        let readable = memory::readable_len(addr, total);
        if readable < total {
            return Err(unreadable(total, readable));
        }
        // SAFETY: as above, for the whole array.
        Ok(unsafe { layout.copy(address) })
    }

    /// Parses a copied array. `bytes` starts at the header and must hold
    /// every element the header claims.
    pub fn from_bytes(address: u64, bytes: &[u8]) -> Result<ArrayCopy, ArrayError> {
        let header_bytes = bytes.get(..HEADER_BYTES).ok_or(ArrayError::Unreadable {
            address,
            wanted: HEADER_BYTES,
            readable: bytes.len(),
        })?;
        let layout = Layout::parse(address, header_bytes)?;
        let total = HEADER_BYTES + layout.data_bytes();
        let data = bytes
            .get(HEADER_BYTES..total)
            .ok_or(ArrayError::Unreadable {
                address,
                wanted: total,
                readable: bytes.len(),
            })?;
        Ok(layout.with(address, data.to_vec()))
    }

    /// The elements as 32-bit hashes (the low 4 bytes of each element).
    #[must_use]
    pub fn u32s(&self) -> Vec<u32> {
        self.data
            .chunks_exact(self.element_size)
            .map(|e| u32::from_le_bytes(e[..4].try_into().unwrap()))
            .collect()
    }

    /// The elements as 32-bit hashes, if they are 4 bytes each.
    pub fn hashes(&self) -> Result<Vec<u32>, ArrayError> {
        if self.element_size != 4 {
            return Err(ArrayError::ElementSize {
                address: self.address,
                size: self.element_size,
            });
        }
        Ok(self.u32s())
    }

    /// Each element's first 8 bytes as two 32-bit words (e.g. a label hash
    /// and its type), if elements are 8 bytes or more.
    pub fn u32_pairs(&self) -> Result<Vec<[u32; 2]>, ArrayError> {
        if self.element_size < 8 {
            return Err(ArrayError::ElementSize {
                address: self.address,
                size: self.element_size,
            });
        }
        Ok(self
            .data
            .chunks_exact(self.element_size)
            .map(|e| {
                let word = |at: usize| u32::from_le_bytes(e[at..at + 4].try_into().unwrap());
                [word(0), word(4)]
            })
            .collect())
    }
}

/// `address` as one an array or a cell could be at: aligned, and no small
/// number. Says nothing about what is there.
fn plausible(address: u64) -> Option<usize> {
    let addr = usize::try_from(address).ok()?;
    (address >= memory::LOWEST && addr % 8 == 0).then_some(addr)
}

/// The game's managed script array (`scrArray`), as a [`Signature`] names it.
/// There are no values of this type; it goes in an [`In`] or an [`Out`]:
///
/// | in a signature | in the game | a caller passes | a hook is given |
/// |---|---|---|---|
/// | `In<Array>` | a `scrArray*` the native reads | a [`LiveArray`] | a [`LiveArray`] |
/// | `Out<Array>` | a `scrArray**` it answers into | a `&mut` [`OutArray`] | a [`ScriptPointer`] with a [`list`](ScriptPointer::list) |
#[derive(Debug)]
pub struct Array {
    _never: Infallible,
    /// Makes this unsized, which `In<T>` and `Out<T>` for any other `T` are
    /// not, so that these two can have a `Param` of their own.
    _elements: [u32],
}

impl Param for In<Array> {
    type Arg<'a> = LiveArray<'a>;
    type Given<'c> = LiveArray<'c>;
}

impl Param for Out<Array> {
    type Arg<'a> = &'a mut OutArray;
    type Given<'c> = ScriptPointer<'c, Self>;

    unsafe fn answered(out: &mut &mut OutArray) {
        // Emptied, so that a later answer can't be mistaken for this one.
        let array = LiveArray::at(std::mem::take(&mut out.cell[0]));
        out.array = array.read();
    }
}

/// An array of the game's (or [`NULL`](Self::NULL)) that is there for all of
/// `'a`: one a script passed to a hooked native, or one a native answered
/// ([`ScriptPointer::list`]).
///
/// Reading copies it. Of a list a native answered, nothing is left once the
/// game's code runs again, so this does not compile:
///
/// ```compile_fail,E0502
/// vise::native_hook! {
///     static LISTS: vise::natives::VEHICLE::_GET_MOD_ITEMS_FOR_SLOT = |call, _, _, _, out| {
///         call.forward();
///         let list = out.list(call);
///         call.forward(); // answers another
///         let _ = list.map(|list| list.hashes());
///     };
/// }
/// ```
///
/// Nor does keeping one after the hook, or handing it to another thread.
#[derive(Clone, Copy)]
pub struct LiveArray<'a>(u64, PhantomData<(&'a (), *const ())>);

impl<'a> LiveArray<'a> {
    /// No array.
    pub const NULL: Self = Self::at(0);

    const fn at(address: u64) -> Self {
        Self(address, PhantomData)
    }

    /// The array at `address`.
    ///
    /// # Safety
    /// `address` must be 0 or that of an array of the game's, which must stay
    /// there for all of `'a`, and this must be the script thread.
    #[must_use]
    pub const unsafe fn from_address(address: u64) -> Self {
        Self::at(address)
    }

    #[must_use]
    pub const fn address(self) -> u64 {
        self.0
    }

    #[must_use]
    pub const fn is_null(self) -> bool {
        self.0 == 0
    }

    fn layout(self) -> Result<Layout, ArrayError> {
        let address = self.0;
        if address == 0 {
            return Err(ArrayError::Null);
        }
        plausible(address).ok_or(ArrayError::Unreadable {
            address,
            wanted: HEADER_BYTES,
            readable: 0,
        })?;
        // SAFETY: an array is there, and this is the script thread, on which
        // the game changes it (`from_address`, and this can't be sent).
        unsafe { Layout::at(address) }
    }

    /// Copies the array; an error if its header does not look like one.
    pub fn read(self) -> Result<ArrayCopy, ArrayError> {
        let layout = self.layout()?;
        // SAFETY: as in `layout`, and the elements are as its header says.
        Ok(unsafe { layout.copy(self.0) })
    }

    /// Its elements as 32-bit hashes; none for a null array; an error if its
    /// elements are not 4 bytes.
    pub fn hashes(self) -> Result<Vec<u32>, ArrayError> {
        hashes(self.read().as_ref())
    }

    /// Replaces its 4-byte elements with `items` and sets its count to
    /// `items.len()`, which must not exceed its current count (so every
    /// written byte is already the array's). The capacity is left as
    /// allocated.
    ///
    /// A script's own argument stays changed after the hook; see
    /// [`edit_temporarily`](Self::edit_temporarily) to put it back.
    pub fn shrink_to(self, items: &[u32]) -> Result<(), ArrayError> {
        let count = self.layout()?.count;
        self.rewrite(items, count)
    }

    /// To rewrite its 4-byte elements more than once, and have them all back
    /// in the end: for asking a native about other values, say, in an array
    /// of the script's own.
    pub fn edit_temporarily(self) -> Result<TemporaryEdit<'a>, ArrayError> {
        let original = self.read()?.hashes()?;
        Ok(TemporaryEdit {
            array: self,
            original,
        })
    }

    /// Replaces its 4-byte elements with `items`, of which there may be as many
    /// as `held`: a count the array has had.
    fn rewrite(self, items: &[u32], held: usize) -> Result<(), ArrayError> {
        let address = self.0;
        let layout = self.layout()?;
        if layout.element_size != 4 {
            return Err(ArrayError::ElementSize {
                address,
                size: layout.element_size,
            });
        }
        let room = held.min(layout.capacity);
        if items.len() > room {
            return Err(ArrayError::TooLong {
                address,
                items: items.len(),
                room,
            });
        }
        // `layout` read from there, so it is an address in this process.
        let addr = address as usize;
        let total = HEADER_BYTES + 4 * items.len();
        // Reading an array says nothing about writing it: one of a script's
        // constants may be read-only.
        if memory::writable_len(addr, total) < total {
            return Err(ArrayError::NotWritable { address });
        }
        // SAFETY: the header and `items.len()` elements are the array's own,
        // as it has held that many, and writable. It is there, and this is the
        // script thread (as in `layout`); nothing borrows from it, as reads
        // copy.
        unsafe {
            let data = (addr + HEADER_BYTES) as *mut u32;
            for (n, &item) in items.iter().enumerate() {
                data.add(n).write_unaligned(item);
            }
            let counts = (addr + 8) as *mut u64;
            let capacity_half = counts.read() & 0xFFFF_FFFF_0000_0000;
            counts.write(capacity_half | items.len() as u64);
        }
        Ok(())
    }

    /// Writes `value` at byte `offset` of its elements, which must lie
    /// within its current elements.
    ///
    /// # Safety
    /// The elements must be such that the game can use them with `value`
    /// there. Those of 8 bytes and more may hold pointers.
    pub unsafe fn write_u32(self, offset: usize, value: u32) -> Result<(), ArrayError> {
        let address = self.0;
        let elements = self.layout()?.data_bytes();
        if offset.checked_add(4).is_none_or(|end| end > elements) {
            return Err(ArrayError::OutOfBounds {
                address,
                offset,
                elements,
            });
        }
        // `layout` read from there, so it is an address in this process.
        let at = address as usize + HEADER_BYTES + offset;
        if memory::writable_len(at, 4) < 4 {
            return Err(ArrayError::NotWritable { address });
        }
        // SAFETY: these 4 bytes lie within the elements (checked above) and
        // are writable; the rest is as in `rewrite`, and what they mean the
        // caller's contract.
        unsafe { (at as *mut u32).write_unaligned(value) };
        Ok(())
    }
}

impl fmt::Debug for LiveArray<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "LiveArray({:#x})", self.0)
    }
}

impl FromCells for LiveArray<'_> {
    const CELLS: usize = 1;
    unsafe fn from_cells(cells: &[u64]) -> Self {
        Self::at(cells[0])
    }
}

impl NativeArg for LiveArray<'_> {
    fn push_to(&mut self, call: &mut NativeCall) {
        call.push_u64(self.0);
    }
}

/// An array whose elements are for changing and changing back, from
/// [`LiveArray::edit_temporarily`]. The ones it had come back when this is dropped.
#[derive(Debug)]
pub struct TemporaryEdit<'a> {
    array: LiveArray<'a>,
    original: Vec<u32>,
}

impl TemporaryEdit<'_> {
    /// The elements it had.
    #[must_use]
    pub fn original(&self) -> &[u32] {
        &self.original
    }

    /// Makes `items` its elements, of which there may be as many as it had.
    pub fn set(&mut self, items: &[u32]) -> Result<(), ArrayError> {
        self.array.rewrite(items, self.original.len())
    }
}

impl Drop for TemporaryEdit<'_> {
    fn drop(&mut self) {
        // It took as many before, unless nothing could be written at all.
        let _ = self.array.rewrite(&self.original, self.original.len());
    }
}

impl ScriptPointer<'_, Out<Array>> {
    /// The array the game's handler answered into this cell of the script's
    /// (maybe null), until more of the game's code runs in this `call`.
    ///
    /// An error before [`HookedCall::forward`]: what the cell holds then is
    /// anyone's guess. Also after [`HookedCall::ask`] or [`HookedCall::call`],
    /// until the call is forwarded again.
    pub fn list<'b, S: Signature>(
        self,
        call: &'b HookedCall<'_, S>,
    ) -> Result<LiveArray<'b>, ArrayError> {
        if !call.forwarded() {
            return Err(ArrayError::NotAnswered);
        }
        if !call.list_is_there() {
            return Err(ArrayError::Outdated);
        }
        let address = self.address();
        let cell = plausible(address).ok_or(ArrayError::Unreadable {
            address,
            wanted: 8,
            readable: 0,
        })?;
        // SAFETY: the script's cell, which waits in this call, or
        // `ScriptPointer::from_address`'s contract. The native has run, so it holds
        // null or an array (`Native::with_signature`'s contract).
        Ok(LiveArray::at(unsafe { (cell as *const u64).read() }))
    }

    /// Copies the array the game's handler answered: [`list`](Self::list)
    /// and [`LiveArray::read`].
    pub fn read<S: Signature>(self, call: &HookedCall<'_, S>) -> Result<ArrayCopy, ArrayError> {
        self.list(call)?.read()
    }

    /// The hashes of the array the game's handler answered: [`list`](Self::list)
    /// and [`LiveArray::hashes`].
    pub fn hashes<S: Signature>(self, call: &HookedCall<'_, S>) -> Result<Vec<u32>, ArrayError> {
        self.list(call)?.hashes()
    }
}

/// A cell of your own for a `scrArray**` out-argument: pass `&mut out` to a
/// native with a signature ([`NativeInvoker::call`](crate::NativeInvoker::call),
/// [`HookedCall::call`]), and it holds a copy of the list the native answered, to
/// keep for as long as you like.
///
/// The cell is zeroed and oversized, in case a native writes an inline struct
/// instead (VISE's trainer does the same for entity arrays).
#[repr(C, align(16))]
#[derive(Debug)]
pub struct OutArray {
    /// First, as the native is given the address of the whole.
    cell: [u64; 8],
    array: Result<ArrayCopy, ArrayError>,
}

impl Default for OutArray {
    fn default() -> Self {
        Self::new()
    }
}

impl OutArray {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            cell: [0; 8],
            array: Err(ArrayError::NotAnswered),
        }
    }

    /// The array the native answered; [`ArrayError::Null`] if it answered
    /// none.
    pub fn array(&self) -> Result<&ArrayCopy, ArrayError> {
        self.array.as_ref().map_err(Clone::clone)
    }

    /// As [`array`](Self::array), to keep.
    pub fn into_array(self) -> Result<ArrayCopy, ArrayError> {
        self.array
    }

    /// Its elements as 32-bit hashes; none if the native answered no array;
    /// an error if its elements are not 4 bytes.
    pub fn hashes(&self) -> Result<Vec<u32>, ArrayError> {
        hashes(self.array.as_ref())
    }
}

/// The elements of a list that was read, a null one having none.
fn hashes(read: Result<&ArrayCopy, &ArrayError>) -> Result<Vec<u32>, ArrayError> {
    match read {
        Ok(array) => array.hashes(),
        Err(ArrayError::Null) => Ok(Vec::new()),
        Err(why) => Err(why.clone()),
    }
}

/// A stat ID as the `STAT_ID_*` natives read it through a pointer (pass
/// `&id`): `{base, qualifier, owner, 0xFFFFFFFF}`, 16-byte aligned. VISE's
/// trainer builds its training stats this way
/// (`plugins/vise-menu/src/training_levels.cpp`).
#[repr(C, align(16))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatId([u32; 4]);

impl StatId {
    /// `base` (e.g. `joaat("kitcollected")`), qualified by `qualifier`
    /// (e.g. a kit item; 0 for none) for `owner` (e.g. `joaat("story000")`).
    #[must_use]
    pub const fn new(base: u32, qualifier: u32, owner: u32) -> Self {
        Self([base, qualifier, owner, u32::MAX])
    }

    /// The four words as passed, e.g. to recognise an ID a native was given.
    #[must_use]
    pub const fn words(&self) -> [u32; 4] {
        self.0
    }

    /// The stat ID a native was given a pointer to (e.g. in its detour),
    /// if that memory is readable.
    ///
    /// # Safety
    /// As for [`memory::read_bytes`]: nothing may free or write the memory
    /// there while this runs.
    #[must_use]
    pub unsafe fn read(address: u64) -> Option<Self> {
        // SAFETY: the caller's contract.
        let bytes = unsafe { memory::read_bytes(address, 16) }?;
        let word = |n: usize| u32::from_le_bytes(bytes[4 * n..4 * n + 4].try_into().unwrap());
        Some(Self([word(0), word(1), word(2), word(3)]))
    }

    #[must_use]
    pub const fn base(&self) -> u32 {
        self.0[0]
    }

    #[must_use]
    pub const fn qualifier(&self) -> u32 {
        self.0[1]
    }

    #[must_use]
    pub const fn owner(&self) -> u32 {
        self.0[2]
    }
}

#[cfg(feature = "natives")]
impl crate::NativeInvoker<'_> {
    /// The value of a yes/no stat; `None` if the game has no such stat. Ask for
    /// the type the stat has: the game doesn't check, and what it answers for
    /// another means nothing.
    pub fn stat_bool(self, stat: &StatId) -> crate::Result<Option<bool>> {
        let mut cell = 0;
        let read = self.call(STATS::STAT_ID_GET_BOOL, (stat, &mut cell))?;
        // The game writes one byte of the cell.
        Ok(read.then_some(cell as u8 != 0))
    }

    /// As [`stat_bool`](Self::stat_bool), for a whole number.
    pub fn stat_i32(self, stat: &StatId) -> crate::Result<Option<i32>> {
        let mut value = 0;
        let read = self.call(STATS::STAT_ID_GET_INT, (stat, &mut value))?;
        Ok(read.then_some(value))
    }

    /// As [`stat_bool`](Self::stat_bool), for a decimal number.
    pub fn stat_f32(self, stat: &StatId) -> crate::Result<Option<f32>> {
        let mut value = 0.0;
        let read = self.call(STATS::STAT_ID_GET_FLOAT, (stat, &mut value))?;
        Ok(read.then_some(value))
    }
}

struct Layout {
    header: [u64; 5],
    count: usize,
    capacity: usize,
    element_size: usize,
}

impl Layout {
    /// The header at `address`.
    ///
    /// # Safety
    /// [`HEADER_BYTES`] must be readable there, and nothing may write them
    /// meanwhile.
    unsafe fn at(address: u64) -> Result<Self, ArrayError> {
        // SAFETY: the caller's contract; bytes need no alignment.
        let bytes = unsafe { (address as usize as *const [u8; HEADER_BYTES]).read() };
        Self::parse(address, &bytes)
    }

    /// The array at `address`, whose header this is.
    ///
    /// # Safety
    /// As for [`at`](Self::at), for the header and the elements it claims.
    unsafe fn copy(self, address: u64) -> ArrayCopy {
        let data = (address as usize + HEADER_BYTES) as *const u8;
        // SAFETY: the caller's contract; the bytes are only borrowed here.
        let data = unsafe { std::slice::from_raw_parts(data, self.data_bytes()) }.to_vec();
        self.with(address, data)
    }

    fn with(self, address: u64, data: Vec<u8>) -> ArrayCopy {
        ArrayCopy {
            address,
            header: self.header,
            count: self.count,
            capacity: self.capacity,
            element_size: self.element_size,
            data,
        }
    }

    fn parse(address: u64, bytes: &[u8]) -> Result<Self, ArrayError> {
        let mut header = [0u64; 5];
        for (q, cell) in header.iter_mut().zip(bytes.chunks_exact(8)) {
            *q = u64::from_le_bytes(cell.try_into().unwrap());
        }
        let bad = |why| ArrayError::BadHeader {
            address,
            header,
            why,
        };
        let count = (header[1] & 0xFFFF_FFFF) as usize;
        let capacity = (header[1] >> 32) as usize;
        let element_size = header[2] as usize;
        if !matches!(element_size, 4 | 8 | 16) {
            return Err(bad("element size is not 4, 8 or 16"));
        }
        if count > capacity {
            return Err(bad("count above capacity"));
        }
        if count > MAX_ELEMENTS {
            return Err(bad("implausibly many elements"));
        }
        Ok(Self {
            header,
            count,
            capacity,
            element_size,
        })
    }

    fn data_bytes(&self) -> usize {
        self.count * self.element_size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NativeArgs;

    /// The header of a full list of `count` hashes.
    fn list_of(count: u64) -> [u64; 5] {
        [0x1000, count << 32 | count, 4, 0x21, 0x2000]
    }

    fn bytes(header: [u64; 5], data: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = header.iter().flat_map(|q| q.to_le_bytes()).collect();
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn a_list_that_is_not_all_readable_is_refused() {
        let err = ArrayCopy::from_bytes(1, &bytes(list_of(146), &[0; 64])).unwrap_err();
        assert_eq!(
            err,
            ArrayError::Unreadable {
                address: 1,
                wanted: 0x28 + 146 * 4,
                readable: 0x28 + 64
            }
        );
    }

    #[test]
    fn hashes_are_read_one_after_another() {
        let hashes: Vec<u32> = (0..16).map(|n| 0x0102_0300 + n).collect();
        let data: Vec<u8> = hashes.iter().flat_map(|h| h.to_le_bytes()).collect();
        let arr = ArrayCopy::from_bytes(1, &bytes(list_of(16), &data)).unwrap();
        assert_eq!(arr.u32s(), hashes);
    }

    #[test]
    fn wider_elements_use_their_low_half() {
        let header = [0, 0x2_0000_0002, 8, 0x21, 0];
        let data = [
            0x11u8, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x22, 0, 0, 0, 0, 0, 0, 0,
        ];
        let arr = ArrayCopy::from_bytes(0, &bytes(header, &data)).unwrap();
        assert_eq!(arr.u32s(), [0x11, 0x22]);
    }

    #[test]
    fn empty_array_is_valid() {
        let arr = ArrayCopy::from_bytes(0, &bytes([0, 0x4_0000_0000, 4, 0x21, 0], &[])).unwrap();
        assert_eq!(arr.u32s(), Vec::<u32>::new());
    }

    #[test]
    fn bogus_headers_are_rejected() {
        let bad = |header| ArrayCopy::from_bytes(0, &bytes(header, &[0; 64])).unwrap_err();
        assert!(matches!(
            bad([0, 0x1_0000_0001, 3, 0, 0]),
            ArrayError::BadHeader { .. }
        ));
        assert!(matches!(
            bad([0, 0x1_0000_0002, 4, 0, 0]),
            ArrayError::BadHeader {
                why: "count above capacity",
                ..
            }
        ));
        assert!(matches!(
            bad([0, 0xFFFF_FFFF_FFFF_FFFF, 4, 0, 0]),
            ArrayError::BadHeader { .. }
        ));
        assert!(ArrayCopy::from_bytes(0, &[0; 8]).is_err());
    }

    #[test]
    fn addresses_of_nothing_are_errors() {
        // SAFETY: neither is an address anything lives at.
        unsafe {
            assert_eq!(ArrayCopy::read(0).unwrap_err(), ArrayError::Null);
            assert!(ArrayCopy::read(0x1234_5679).is_err());
        }
        assert_eq!(
            LiveArray::NULL.hashes(),
            Ok(Vec::new()),
            "no array, no hashes"
        );
        assert_eq!(LiveArray::NULL.read().unwrap_err(), ArrayError::Null);
        // Not where an array could be, so not looked at.
        for address in [8, 0x1234_5679] {
            let unreadable = LiveArray::at(address).read().unwrap_err();
            assert!(matches!(unreadable, ArrayError::Unreadable { .. }));
        }
        assert_eq!(OutArray::new().hashes(), Err(ArrayError::NotAnswered));
    }

    /// An array of 32-bit `items` with room for as many, as the game has them.
    fn game_array(items: &[u32]) -> Vec<u64> {
        let count = items.len() as u64;
        let mut array = vec![0x7fff_0000, count << 32 | count, 4, 0x21, 0];
        array.extend(items.chunks(2).map(|pair| {
            let high = pair.get(1).copied().unwrap_or(0xDEAD);
            u64::from(high) << 32 | u64::from(pair[0])
        }));
        array
    }

    #[test]
    fn live_arrays_are_read_where_they_are() {
        let array = game_array(&[1, 2, 3]);
        let address = array.as_ptr() as u64;
        // SAFETY: the array above.
        let live = unsafe { LiveArray::from_address(address) };
        let read = live.read().unwrap();
        assert_eq!((read.address, read.count, read.capacity), (address, 3, 3));
        assert_eq!(live.hashes(), Ok(vec![1, 2, 3]));
        // As a checked read has it, where the system can be asked.
        // SAFETY: as above.
        let checked = unsafe { ArrayCopy::read(address) };
        assert_eq!(checked.is_ok(), cfg!(any(windows, target_os = "linux")));
        if let Ok(checked) = checked {
            assert_eq!(checked.header, read.header);
            assert_eq!(checked.data, read.data);
        }
    }

    #[test]
    fn live_arrays_are_rewritten_within_their_elements() {
        let mut array = game_array(&[1, 2, 3]);
        // SAFETY: the array above, which nothing else uses before `after`.
        let live = unsafe { LiveArray::from_address(array.as_mut_ptr() as u64) };
        let too_long = live.shrink_to(&[7; 4]).unwrap_err();
        assert!(matches!(too_long, ArrayError::TooLong { room: 3, .. }));
        // SAFETY: plain numbers.
        let outside = unsafe { live.write_u32(12, 7) }.unwrap_err();
        assert!(matches!(outside, ArrayError::OutOfBounds { .. }));
        if !cfg!(any(windows, target_os = "linux")) {
            let unknown = live.shrink_to(&[7]).unwrap_err();
            assert!(matches!(unknown, ArrayError::NotWritable { .. }));
            return;
        }
        {
            let mut edit = live.edit_temporarily().unwrap();
            edit.set(&[9]).unwrap();
            assert_eq!(live.hashes(), Ok(vec![9]));
            edit.set(&[]).unwrap();
            edit.set(&[4, 5, 6]).unwrap();
            assert!(edit.set(&[4, 5, 6, 7]).is_err());
            assert_eq!(edit.original(), [1, 2, 3]);
            edit.set(&[]).unwrap();
        }
        assert_eq!(live.hashes(), Ok(vec![1, 2, 3]), "all back");
        live.shrink_to(&[8, 9]).unwrap();
        // SAFETY: plain numbers.
        unsafe { live.write_u32(4, 7) }.unwrap();
        let after = live.read().unwrap();
        assert_eq!((after.count, after.capacity), (2, 3));
        assert_eq!(after.hashes(), Ok(vec![8, 7]));
        assert_eq!(array[6], 0xDEAD_0000_0003, "the rest as it was");
    }

    #[test]
    fn typed_views_check_element_size() {
        let header = [0, 0x2_0000_0002, 8, 0x21, 0];
        let data = [1u8, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 0, 0];
        let arr = ArrayCopy::from_bytes(7, &bytes(header, &data)).unwrap();
        assert_eq!(arr.u32_pairs().unwrap(), [[1, 2], [3, 4]]);
        assert_eq!(
            arr.hashes().unwrap_err(),
            ArrayError::ElementSize {
                address: 7,
                size: 8
            }
        );
    }

    #[test]
    fn stat_ids_and_cells_have_the_game_layout() {
        let id = StatId::new(0xbb8d_6a51, 0x6ee4_bce0, 0x5b5e_effe);
        assert_eq!(
            id.words(),
            [0xbb8d_6a51, 0x6ee4_bce0, 0x5b5e_effe, u32::MAX]
        );
        assert_eq!((size_of::<StatId>(), align_of::<StatId>()), (16, 16));
        let mut call = NativeCall::new();
        // SAFETY: only compared, never read.
        let mut given = unsafe { <(LiveArray, ScriptPointer<Out<Array>>)>::from_cells(&[5, 6]) };
        assert_eq!((given.0.address(), given.1.address()), (5, 6));
        given.push_all(&mut call);
        assert_eq!(call.arg_cells(), [5, 6]);
    }

    /// The stat whose qualifier is 0 is one the game doesn't have.
    #[cfg(feature = "natives")]
    #[test]
    fn stats_are_read_by_type() {
        use crate::{NativeInvoker, host::HostSlot, sys};

        unsafe extern "C" fn invoke(
            _: *mut std::ffi::c_void,
            hash: u64,
            call: *mut sys::vise_native_ctx_v1,
        ) -> sys::vise_status_t {
            // SAFETY: the readers' own calls: a stat ID, and a place for the
            // value, of which the game writes these many bytes.
            unsafe {
                let call = &mut *call;
                let exists = (*(call.args[0] as *const StatId)).qualifier() != 0;
                let out = call.args[1];
                if hash == STATS::STAT_ID_GET_BOOL.hash().0 {
                    *(out as *mut u8) = u8::from(exists);
                } else if hash == STATS::STAT_ID_GET_INT.hash().0 {
                    *(out as *mut i32) = -7;
                } else {
                    assert_eq!(hash, STATS::STAT_ID_GET_FLOAT.hash().0);
                    *(out as *mut f32) = 0.5;
                }
                call.return_count = 1;
                call.returns[0] = u64::from(exists);
            }
            sys::VISE_OK
        }
        static SLOT: HostSlot = HostSlot::new("Test");
        // SAFETY: every field is a nullable pointer or integer.
        let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        api.invoke_native = Some(invoke);
        // SAFETY: `api` outlives the slot's use of it, and `invoke` can be
        // called anywhere.
        let natives =
            unsafe { NativeInvoker::new_unchecked(SLOT.open(std::ptr::NonNull::from(&api))) };
        let (stat, missing) = (StatId::new(9, 1, 9), StatId::new(9, 0, 9));
        assert_eq!(natives.stat_bool(&stat), Ok(Some(true)));
        assert_eq!(natives.stat_i32(&stat), Ok(Some(-7)));
        assert_eq!(natives.stat_f32(&stat), Ok(Some(0.5)));
        assert_eq!(natives.stat_bool(&missing), Ok(None));
        assert_eq!(natives.stat_i32(&missing), Ok(None));
        assert_eq!(natives.stat_f32(&missing), Ok(None));
        SLOT.close();
    }

    #[test]
    fn array_errors_become_crate_errors() {
        fn rewrite() -> crate::Result<()> {
            LiveArray::NULL.shrink_to(&[1])?;
            Ok(())
        }
        assert_eq!(
            rewrite(),
            Err(Error::msg("no array (null pointer)")),
            "with `?`, in words"
        );
        let err = ArrayError::TooLong {
            address: 0x10,
            items: 3,
            room: 2,
        };
        assert_eq!(err.to_string(), "array @0x10 has room for 2 entries, not 3");
    }
}
