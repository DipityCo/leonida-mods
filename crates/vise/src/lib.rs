//! Safe wrapper for writing VISE plugins in Rust.
//!
//! Implement [`Plugin`] and invoke [`plugin!`] once in a `cdylib` crate. The
//! macro exports `vise_plugin_init` / `vise_plugin_shutdown`. What to build
//! depends on the VISE it is for:
//!
//! | VISE | target | plugin |
//! |---|---|---|
//! | on Windows, or Linux with Wine or Proton | `x86_64-pc-windows-*` | the `.dll`, renamed to `.asi` |
//! | the native Linux build (`libvise_core.so`) | `x86_64-unknown-linux-gnu` | the `.so` |
//!
//! VISE 1.1.0's native Linux build has no hooks; [`Host::has_capability`] tells
//! what the host has.
//!
//! ```no_run
//! use vise::{Host, Plugin, PluginInfo};
//!
//! struct Hello;
//!
//! impl Plugin for Hello {
//!     const INFO: PluginInfo = PluginInfo::new("Hello", "0.1.0", "me");
//!
//!     fn init(_: Host) -> vise::Result<Self> {
//!         log::info!("hello from Rust"); // logs "Hello: hello from Rust"
//!         Ok(Hello)
//!     }
//! }
//!
//! vise::plugin!(Hello);
//! ```
//!
//! Logging with the [`log`](https://docs.rs/log) crate, as here, takes this
//! crate's `log` feature and nothing else: [`plugin!`] sets the logger up
//! before [`Plugin::init`], for every thread and detour. Without the feature
//! there is [`Host::log`]. Either way `vise.log` gets the lines VISE's own
//! `log_level` lets through: `info` and up, unless `vise.ini` says otherwise
//! ([`LogLevel`]). `log::set_max_level` can make one plugin quieter than that.
//!
//! # Calling natives
//!
//! Natives, the functions the game gives its scripts, can be called only on the
//! game's script thread, and only while VISE runs the plugin's tick.
//! [`Plugin::tick`] is given a [`NativeInvoker`], and native calls are methods on
//! it:
//!
//! ```no_run
//! # use vise::{Host, Plugin, PluginInfo};
//! use vise::NativeInvoker;
//! use vise::natives::PLAYER;
//! # struct Hello;
//! # impl Plugin for Hello {
//! # const INFO: PluginInfo = PluginInfo::new("Hello", "0.1.0", "me");
//! # fn init(_: Host) -> vise::Result<Self> { Ok(Hello) }
//!
//! fn tick(&mut self, natives: NativeInvoker<'_>, _dt_seconds: f64) -> vise::Result<()> {
//!     if let Some(ped) = natives.call(PLAYER::PLAYER_PED_ID, ())? {
//!         // `ped` is the player's `Ped`.
//!     }
//!     Ok(())
//! }
//! # }
//! ```
//!
//! It can't be kept after the tick or used on another thread, so a native call
//! in the wrong place does not compile, rather than fail or crash in the game.
//! What each callback is given says what it can do:
//!
//! | callback | is given | natives |
//! |---|---|---|
//! | [`Plugin::tick`] | [`NativeInvoker`] | [`NativeInvoker::call`] |
//! | [`native_hook!`] | [`HookedCall`] | the game's handlers only: [`HookedCall::forward`], [`HookedCall::ask`], [`HookedCall::call`] |
//! | [`Plugin::init`], [`Plugin::shutdown`], [`KeyboardPlugin::key`] | [`Host`] | none: note what to do, for the next tick |
//! | [`HudPlugin::hud`] | [`Hud`] | none |
//!
//! [`NativeInvoker`] has an example of a key press that a tick acts on.
//!
//! # Testing
//!
//! With the `testing` feature, [`testing::FakeGame`] stands in for the game, so
//! that `cargo test` can run code that calls natives.
//!
//! # What is wrapped
//!
//! - the plugin lifecycle and its tick ([`Plugin`]), keyboard ([`KeyboardPlugin`]) and
//!   HUD ([`HudPlugin`]) callbacks;
//! - logging ([`Host::log`], or the `log` crate) and capability queries ([`Capability`]);
//! - native calls, in a tick only ([`NativeInvoker::call`]), and hooks on native
//!   handlers ([`native_hook!`], [`Host::hook`]), both checked by the compiler
//!   against the native's signature ([`Native`]);
//! - direct calls to handlers from a detour ([`Host::handler`],
//!   [`HookedCall::call`]), and plain function hooks ([`Host::register_hook`]), with
//!   the game's executable ([`GameExecutable`]) and checked memory reads ([`memory`]);
//! - a queue ([`Inbox`]) and a never-blocking shared value ([`Shared`]) for
//!   handing data between detours and `tick`;
//! - whether a VISE menu is open ([`Host::is_menu_open`]);
//! - VISE's text labels: a game text's own words, or a mod's in their place
//!   ([`NativeInvoker::set_text_label`]);
//! - Full Kits of a mod's own at the game's vehicle mod shops
//!   ([`NativeInvoker::add_vehicle_kit`]);
//! - VISE's events ([`Host::subscribe`]), one of them for a vehicle at such a
//!   shop ([`VehicleShopVisit`]).
//!
//! Game knowledge, reverse-engineered rather than part of VISE's plugin
//! interface, and tied to a game build:
//! - [`natives`]: every native in VISE's catalog (name, hash, handler
//!   address, and for some the signature), for hooks and calls (default
//!   feature `natives`);
//! - [`rage`]: the game's managed script arrays and stat IDs, and reading a
//!   stat ([`NativeInvoker::stat_bool`], `stat_i32`, `stat_f32`).
//!
//! Not wrapped yet (available raw through [`sys`] and [`Host::with_raw`]):
//! sending events, script fibers, native pause-menu entries, log reading,
//! UI tabs, typed interface calls and the ABI 1.8+ HUD primitives.

// Results and builders that do nothing unless used.
#![warn(clippy::must_use_candidate, clippy::return_self_not_must_use)]

pub use vise_sys as sys;

mod error;
mod events;
mod hook;
mod host;
pub mod hud;
mod inbox;
mod input;
#[cfg(feature = "log")]
mod logger;
pub mod memory;
mod native;
mod native_hook;
mod native_invoker;
#[cfg(feature = "natives")]
pub mod natives;
mod plugin;
pub mod rage;
mod shared;
mod signature;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod text_label;
mod vehicle_shop;

pub use error::{Error, Result};
pub use events::EventInbox;
pub use hook::{GameExecutable, HookHandle};
pub use host::{Capability, Host, LogLevel};
pub use hud::{Color, Hud, Rect, TextAlign};
pub use inbox::Inbox;
pub use input::{Hotkey, Key, KeyEvent};
pub use native::{
    Entity, FromCells, Native, NativeArg, NativeArgs, NativeCall, NativeHandle, NativeHash, Ped,
    Vehicle, joaat,
};
pub use native_hook::{HandlerFn, HookedCall, NativeHook};
pub use native_invoker::NativeInvoker;
pub use plugin::{HudPlugin, KeyboardPlugin, Plugin, PluginInfo};
pub use shared::Shared;
pub use signature::{In, Out, Param, ScriptPointer, Signature, Untyped};
pub use text_label::TEXT_LABEL_MAX;
pub use vehicle_shop::{VehicleKit, VehicleKitError, VehicleShopVisit};

#[doc(hidden)]
pub mod __private {
    pub use crate::native_hook::{NativeCtx, detour_body, run_detour};
    pub use crate::plugin::{Callbacks, NoHud, NoKeyboard, Slot, init, shutdown};
}
