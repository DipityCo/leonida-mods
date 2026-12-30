//! The loose props that come with some parts, such as the Gravekeeper's skull and
//! coffin. The game leaves them out on a car that never had any, and on one whose
//! last ones have gone.

use vise::natives::PROPSET;
use vise::{Host, NativeHandle, NativeInvoker};

/// The only executable these places in its memory are right for: 1.0.2.1.
const TIMESTAMP: u32 = 0x6af7_83d4;
const ENTITY_OF_HANDLE: u64 = 0x00d3_5050;
const PROPS_OF_INDEX: u64 = 0x0034_b9a0;
/// In the entity.
const INDEX: u64 = 0x9c;
/// In its props.
const FLAGS: u64 = 0x4a9;
const NO_NEW_ONES: u8 = 0x80;
const PLACES: u64 = 0x60;
const PLACE_SIZE: u64 = 0x70;
/// In a place: its prop set, 0 if it has none, and the part that came with it.
const PROP_SET: u64 = 0x20;
const PART: u64 = 0x40;

/// Has the game put the props on `car` that come with its parts.
pub fn allow(natives: NativeInvoker<'_>, car: NativeHandle) -> vise::Result<()> {
    if natives.call(PROPSET::_GET_NUM_VEHICLE_PROP_SETS, car)? == 0 {
        natives.call(PROPSET::_ADD_PROP_SET_FOR_VEHICLE, (car, 0))?;
    }
    // No native does this.
    if let Some(props) = props_of(natives.host(), car) {
        let flags = (props + FLAGS) as *mut u8;
        // SAFETY: they live as long as the car, and the flags are a byte the game
        // changes on this thread too.
        unsafe { flags.write_volatile(flags.read_volatile() & !NO_NEW_ONES) };
    }
    Ok(())
}

/// Whether `car` still has the props that came with `part`.
pub fn has_those_of(host: Host, car: NativeHandle, part: u32) -> bool {
    let Some(props) = props_of(host, car) else {
        return false;
    };
    // SAFETY: as above; there are always 8 places.
    let read = |at: u64| unsafe { (at as *const u32).read_volatile() };
    (0..8)
        .map(|place| props + PLACES + place * PLACE_SIZE)
        .any(|place| read(place + PROP_SET) != 0 && read(place + PART) == part)
}

/// Where the game keeps the car's props; `None` if it has no room for any, or the
/// executable is another one.
fn props_of(host: Host, car: NativeHandle) -> Option<u64> {
    #[repr(C, align(16))]
    struct Aligned([u64; 2]);
    type OfHandle = unsafe extern "system" fn(*const Aligned) -> u64;
    type OfIndex = unsafe extern "system" fn(u32) -> u64;

    let game = host.game_executable().ok()?;
    if game.coff_timestamp() != TIMESTAMP {
        return None;
    }
    let handle = Aligned([car.lo, car.hi]);
    // SAFETY: the game's own functions, called as its natives call them, on the
    // script thread, for a car that exists.
    let props = unsafe {
        let entity_of = std::mem::transmute::<u64, OfHandle>(game.base() + ENTITY_OF_HANDLE);
        let props_of = std::mem::transmute::<u64, OfIndex>(game.base() + PROPS_OF_INDEX);
        let entity = entity_of(&raw const handle);
        props_of(((entity + INDEX) as *const u32).read_volatile())
    };
    (props != 0).then_some(props)
}
