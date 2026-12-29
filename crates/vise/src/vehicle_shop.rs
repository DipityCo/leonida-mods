//! The game's vehicle mod shops, as VISE has them in
//! `core/include/vise/vehicle_kits.hpp`: Full Kits of a mod's own (its native
//! `VISE::_VEHICLE_KIT_ADD`), and its event for a vehicle at one. Both need VISE
//! 1.1.0 or newer.

use crate::{Error, Native, NativeCall, NativeHash, NativeInvoker, joaat};
use std::ffi::CString;
use std::fmt;
use std::str::FromStr;

const ADD: Native = Native::new("VISE::_VEHICLE_KIT_ADD", NativeHash(0x5649_5345_564B_4144));

/// A Full Kit for [`NativeInvoker::add_vehicle_kit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleKit<'a> {
    /// The item hash the game is to know the kit by: the mod's choice, not in
    /// use yet, and the same every time, e.g. the [`joaat`](crate::joaat) of
    /// `"my_mod_emerus_red"`.
    pub id: u32,
    /// The vehicle's model, e.g. `"emerus"`.
    pub vehicle: &'a str,
    /// The types of the shops that sell it, each below 48, as in a visit's
    /// [`shop_types`](VehicleShopVisit::shop_types) and in the filter of
    /// `VEHICLE::_GET_MOD_ITEMS_FOR_SLOT`. Each must sell Full Kits of the game's
    /// own for the vehicle; the kit gets its fee from one of the first shop's.
    /// Known ones: 2 Luxury, 3 Hot Rod, 4 Lowrider, 5 Muscle, 6 Off-Road,
    /// 10 Tuner, 12 Chopper, 13 Dirt Bike, 14 Sports Bike.
    pub shop_types: &'a [u32],
    /// What the shop calls it, up to 255 bytes.
    pub name: &'a str,
    /// The text the shop shows with it, up to 255 bytes. `None` leaves it that
    /// of a kit of the game's own.
    pub description: Option<&'a str>,
    /// The mod items it fits, 1 to 256. Any the game doesn't have are left out,
    /// and VISE logs them. The shop calls the kit "Sold Out" while the player has
    /// any of them locked.
    pub parts: &'a [u32],
}

/// Why a [`VehicleKit`] is not on sale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VehicleKitError {
    /// The game is still loading. Try again in a later tick.
    NotReady,
    /// The game has no such vehicle.
    NoVehicle,
    /// One of the shops sells no Full Kits for this vehicle.
    NoKitsAtShop,
    /// The game has none of the parts.
    NoParts,
    /// The id is that of one of the game's own items.
    IdTaken,
    /// VISE could not add it, for the reason of this number in
    /// `vehicle_kits.hpp`; `vise.log` says more.
    Refused(i32),
    /// The native could not be called: [`Error::NotFound`] if VISE is older than
    /// 1.1.0, [`Error::InvalidArg`] if a field is out of its range.
    Call(Error),
}

impl VehicleKitError {
    /// What the native answered.
    fn check(answer: i32) -> Result<(), Self> {
        Err(match answer {
            1 => return Ok(()),
            -1 => Self::NotReady,
            -2 => Self::NoVehicle,
            -3 => Self::NoKitsAtShop,
            -4 => Self::NoParts,
            -6 => Self::IdTaken,
            other => Self::Refused(other),
        })
    }
}

impl fmt::Display for VehicleKitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotReady => "the game is still loading",
            Self::NoVehicle => "the game has no such vehicle",
            Self::NoKitsAtShop => "one of the shops sells no Full Kits for it",
            Self::NoParts => "the game has none of its parts",
            Self::IdTaken => "its id is that of one of the game's own items",
            Self::Refused(answer) => return write!(f, "VISE could not add it ({answer})"),
            Self::Call(error) => return error.fmt(f),
        })
    }
}

impl std::error::Error for VehicleKitError {}

impl From<Error> for VehicleKitError {
    fn from(error: Error) -> Self {
        Self::Call(error)
    }
}

impl NativeInvoker<'_> {
    /// Puts a Full Kit of the mod's own on sale. The game lists it, prices it
    /// and fits it as it does its own kits:
    ///
    /// ```no_run
    /// use vise::{NativeInvoker, VehicleKit, VehicleKitError, joaat};
    ///
    /// /// Whether it is settled, or to be tried again.
    /// fn sell(natives: NativeInvoker<'_>, parts: &[u32]) -> bool {
    ///     let kit = VehicleKit {
    ///         id: joaat("my_mod_emerus_red"),
    ///         vehicle: "emerus",
    ///         shop_types: &[2, 10], // Luxury and Tuner
    ///         name: "Red Emerus",
    ///         description: Some("Red from nose to tail."),
    ///         parts,
    ///     };
    ///     match natives.add_vehicle_kit(&kit) {
    ///         Ok(()) => log::info!("{} is on sale", kit.name),
    ///         Err(VehicleKitError::NotReady) => return false,
    ///         Err(why) => log::warn!("{} is not on sale: {why}", kit.name),
    ///     }
    ///     true
    /// }
    /// ```
    ///
    /// It stays on sale until the game is restarted. Adding one with the same id
    /// replaces it. VISE has room for 256 items of all mods together.
    ///
    /// Needs VISE 1.1.0 or newer: an older one gives an [`Error::NotFound`].
    pub fn add_vehicle_kit(self, kit: &VehicleKit<'_>) -> Result<(), VehicleKitError> {
        let vehicle = CString::new(kit.vehicle).map_err(Error::msg)?;
        let name = CString::new(kit.name).map_err(Error::msg)?;
        let description = CString::new(kit.description.unwrap_or_default()).map_err(Error::msg)?;
        let count = |list: &[u32]| u32::try_from(list.len()).map_err(|_| Error::InvalidArg);
        let mut call = NativeCall::new();
        call.push_u32(kit.id)
            .push(vehicle.as_c_str())
            .push_ptr(kit.shop_types.as_ptr())
            .push_u32(count(kit.shop_types)?)
            .push(name.as_c_str())
            .push(description.as_c_str())
            .push_ptr(kit.parts.as_ptr())
            .push_u32(count(kit.parts)?);
        // SAFETY: what the native takes: three texts, and two arrays, each with
        // its count. It copies them, and checks the values.
        let answer = unsafe {
            self.invoke_native(ADD, &mut call)
                .and_then(|()| call.result())
        };
        VehicleKitError::check(answer.map_err(|why| why.context(ADD.name()))?)
    }
}

/// VISE's event for a vehicle at one of the game's mod shops. It is sent once
/// the garage door opens for the vehicle, then at most once a second while the
/// shop asks for its parts. Needs VISE 1.1.0 or newer.
///
/// ```no_run
/// use vise::{EventInbox, VehicleShopVisit};
///
/// /// To be given to `Host::subscribe` in `Plugin::init`.
/// static VISITS: EventInbox = EventInbox::new(VehicleShopVisit::EVENT);
///
/// /// To be called in `Plugin::tick`.
/// fn greet() {
///     for event in VISITS.drain() {
///         match event.parse::<VehicleShopVisit>() {
///             Ok(visit) if visit.is_vehicle("emerus") => log::info!("an Emerus!"),
///             Ok(_) => {}
///             Err(why) => log::warn!("{why}"),
///         }
///     }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VehicleShopVisit {
    /// The vehicle's item hash; see [`is_vehicle`](Self::is_vehicle).
    pub vehicle: u32,
    /// The shop sells the parts and kits of any of these types: in 1.0.2.1 its
    /// own, and 11 and 16, which every shop has.
    pub shop_types: Vec<u32>,
}

impl VehicleShopVisit {
    /// The event's name.
    pub const EVENT: &'static str = "vise:vehicle_shop";

    /// Whether the vehicle is of this model, e.g. `"emerus"`.
    #[must_use]
    pub fn is_vehicle(&self, model: &str) -> bool {
        self.vehicle == joaat(&format!("{model}_base_spec"))
    }
}

/// Reads the event's JSON, `{"vehicle":4233198284,"shop_types":[2,11,16]}`.
impl FromStr for VehicleShopVisit {
    type Err = Error;

    fn from_str(json: &str) -> Result<Self, Error> {
        let read = || {
            let (_, vehicle) = json.split_once("\"vehicle\":")?;
            let (vehicle, _) = vehicle.split_once([',', '}'])?;
            let (_, types) = json.split_once("\"shop_types\":[")?;
            let (types, _) = types.split_once(']')?;
            let types = types.split(',').filter(|text| !text.is_empty());
            Some(Self {
                vehicle: vehicle.parse().ok()?,
                shop_types: types.map(|t| t.parse().ok()).collect::<Option<_>>()?,
            })
        };
        read().ok_or_else(|| Error::msg(format!("not a {} event: {json}", Self::EVENT)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::HostSlot;
    use crate::sys;
    use std::ffi::{CStr, c_void};
    use std::ptr::NonNull;

    /// Answers as VISE does for a kit it was given right, and -3 at shop 3.
    unsafe extern "C" fn invoke(
        _: *mut c_void,
        hash: u64,
        call: *mut sys::vise_native_ctx_v1,
    ) -> sys::vise_status_t {
        // SAFETY: the wrapper's own call: eight cells, as the native takes.
        unsafe {
            let call = &mut *call;
            assert_eq!((hash, call.arg_count), (0x5649_5345_564B_4144, 8));
            let words = |cell: usize| CStr::from_ptr(call.args[cell] as *const _);
            assert_eq!((words(1), words(4)), (c"emerus", c"Red Emerus"));
            assert!([c"Red all over", c""].contains(&words(5)));
            let list = |cell: usize| {
                let count = call.args[cell + 1] as usize;
                std::slice::from_raw_parts(call.args[cell] as *const u32, count)
            };
            assert_eq!((call.args[0], list(6)), (7, &[10, 11, 12][..]));
            let answer = match list(2) {
                [2] | [2, 10] => 1,
                [2, 3] => -3,
                [4] => -7,
                _ => return sys::VISE_ERR_INVALID_ARG,
            };
            call.returns[0] = u64::from(answer as u32);
            call.return_count = 1;
        }
        sys::VISE_OK
    }

    #[test]
    fn a_visit_is_read_from_its_event() {
        let read = |json: &str| json.parse::<VehicleShopVisit>();
        let visit = read(r#"{"vehicle":4233198284,"shop_types":[2,11,16]}"#).unwrap();
        assert!(visit.is_vehicle("emerus") && !visit.is_vehicle("furia"));
        assert_eq!(visit.shop_types, [2, 11, 16]);
        let visit = read(r#"{"shop_types":[],"vehicle":1}"#).unwrap();
        assert_eq!((visit.vehicle, visit.shop_types.len()), (1, 0));
        for other in [
            "",
            "{}",
            r#"{"vehicle":1}"#,
            r#"{"vehicle":-1,"shop_types":[2]}"#,
            r#"{"vehicle":1,"shop_types":[2,x]}"#,
        ] {
            assert!(read(other).is_err(), "{other}");
        }
    }

    #[test]
    fn a_kit_is_passed_on_and_its_answer_read() {
        static SLOT: HostSlot = HostSlot::new("Test");
        // SAFETY: every field is a nullable pointer or integer.
        let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        api.invoke_native = Some(invoke);
        // SAFETY: `api` outlives the slot's use of it, and `invoke` can be
        // called anywhere.
        let natives = unsafe { NativeInvoker::new_unchecked(SLOT.open(NonNull::from(&api))) };
        let kit = VehicleKit {
            id: 7,
            vehicle: "emerus",
            shop_types: &[2],
            name: "Red Emerus",
            description: Some("Red all over"),
            parts: &[10, 11, 12],
        };
        let add = |kit| natives.add_vehicle_kit(&kit);
        assert_eq!(add(kit), Ok(()));
        let undescribed = VehicleKit {
            description: None,
            ..kit
        };
        assert_eq!(add(undescribed), Ok(()));
        let add_at = |shop_types| add(VehicleKit { shop_types, ..kit });
        assert_eq!(add_at(&[2, 10]), Ok(()));
        assert_eq!(add_at(&[2, 3]), Err(VehicleKitError::NoKitsAtShop));
        assert_eq!(add_at(&[4]), Err(VehicleKitError::Refused(-7)));
        let refused = Err(VehicleKitError::Call(Error::InvalidArg.context(ADD.name())));
        assert_eq!(add_at(&[48]), refused);
        let nul = VehicleKit {
            name: "Red\0Emerus",
            ..kit
        };
        assert!(matches!(
            add(nul),
            Err(VehicleKitError::Call(Error::Other(_)))
        ));
        SLOT.close();
    }
}
