//! Every GTA VI native in VISE's catalog, as a [`Native`]: its name, 64-bit
//! hash, handler address in [`BUILD`] and, for the ones that have been
//! written down so far, signature. Those can be called from a tick, hooked,
//! or run from a detour as they are:
//!
//! ```no_run
//! use vise::natives::{PLAYER, VEHICLE};
//!
//! vise::native_hook! {
//!     static SLOTS: VEHICLE::_GET_VEHICLE_MOD_ITEM_SLOT = |call, item| {
//!         call.forward();
//!         log::info!("{item:#x} goes in {:x?}", call.result());
//!     };
//! }
//!
//! fn tick(natives: vise::NativeInvoker<'_>) -> vise::Result<()> {
//!     let ped = natives.call(PLAYER::PLAYER_PED_ID, ())?;
//!     log::info!("the player is {ped:?}");
//!     natives.host().hook(&SLOTS)?;
//!     Ok(())
//! }
//! ```
//!
//! The rest are [`Untyped`](crate::Untyped) until you say what they take
//! ([`Native::with_signature`]). VISE's `docs/natives-verified-<build>.md`
//! and `docs/re-shards` have signatures for most, though its reports do not
//! always agree. To give a native one for everybody, add a line to
//! `natives/signatures.txt`.
//!
//! This is game knowledge, not VISE's plugin interface: names are
//! rage.tools' canonical ones and handler addresses are VISE's
//! binary-verified ones, for one game build ([`BUILD`]). Hooks and
//! [`Host::handler`](crate::Host::handler) refuse any other build. Natives
//! VISE adds itself (the `0x56495345…` "VISE" hashes) are not game natives
//! and are not listed.
//!
//! `build.rs` compiles this from VISE's `profiles/natives.<build>.json`, in the
//! submodule `vendor/VISE` (MIT-licensed). Only the natives a plugin uses end up in it.
//! Turn off the default `natives` feature to leave the module out.

#![allow(non_snake_case)]

include!(concat!(env!("OUT_DIR"), "/natives.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_addresses_checked_by_hand() {
        assert_eq!(BUILD, "1.0.2.1");
        assert_eq!(
            VEHICLE::_GET_MOD_ITEMS_FOR_SLOT.hash(),
            NativeHash(0x0E0F_D900_737C_79F8)
        );
        assert_eq!(
            VEHICLE::_GET_MOD_ITEMS_FOR_SLOT.handler_rva(),
            Some(0x04A8_4430)
        );
        assert_eq!(VEHICLE::_GET_MOD_ITEMS_FOR_SLOT.build(), Some(BUILD));
        assert_eq!(STATS::STAT_ID_GET_BOOL.handler_rva(), Some(0x0446_3CC0));
        assert_eq!(
            PLAYER::PLAYER_PED_ID.hash(),
            NativeHash(0x6471_F11F_F69D_8A77)
        );
        assert_eq!(
            PLAYER::SET_POLICE_IGNORE_PLAYER.hash(),
            NativeHash(0x3CDC_5451_252F_7504)
        );
        assert_eq!(ALL.len(), 6829);
        assert!(ALL.contains(&PLAYER::PLAYER_PED_ID.untyped()));
        assert!(ALL.contains(&VEHICLE::DELETE_VEHICLE));
    }
}
