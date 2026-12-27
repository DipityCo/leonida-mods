//! standout-customs: sell an unlocked standout vehicle's look as a Full Kit
//! for its base model at the car's preferred shop.
//!
//! When a car gets to the Customs that sells its standouts, VISE puts a Full
//! Kit on sale for each one found in the game's progression (see `kits`). The
//! standouts come from `catalog`.
//!
//! The debug tools (the dump that writes the standouts file, and what helps to
//! check a kit) are in `tools`, built only with the `debug-tools` feature.

mod catalog;
mod kits;
#[cfg(any(test, feature = "debug-tools"))]
#[cfg_attr(not(feature = "debug-tools"), allow(dead_code))]
mod standouts_file;

// The debug tools and what only they use.
#[cfg(feature = "debug-tools")]
mod car;
#[cfg(feature = "debug-tools")]
mod dump;
#[cfg(all(test, feature = "debug-tools"))]
mod fake_car;
#[cfg(feature = "debug-tools")]
mod game;
#[cfg(feature = "debug-tools")]
mod menu;
#[cfg(feature = "debug-tools")]
mod names;
#[cfg(feature = "debug-tools")]
mod report;
#[cfg(feature = "debug-tools")]
mod tools;

use vise::{Capability, Host, NativeInvoker, Plugin, PluginInfo};
#[cfg(feature = "debug-tools")]
use vise::{Hud, HudPlugin, KeyEvent, KeyboardPlugin};

#[derive(Debug, Default)]
pub struct StandoutCustoms {
    kits: kits::Kits,
    #[cfg(feature = "debug-tools")]
    tools: tools::Tools,
}

/// For testing a standout's Full Kit: counts every standout as found whatever
/// the progression record says (see `kits`). On in `debug-tools` builds only,
/// so the default (release) build always follows the progression record.
const SKIP_PROGRESSION: bool = cfg!(feature = "debug-tools");

impl Plugin for StandoutCustoms {
    const INFO: PluginInfo = PluginInfo::new(
        "standout-customs",
        env!("CARGO_PKG_VERSION"),
        "leonida-mods",
    );

    fn init(host: Host) -> vise::Result<Self> {
        if !host.has_capability(Capability::Natives) {
            log::warn!("host lacks the \"natives\" capability");
        }
        #[cfg(feature = "debug-tools")]
        {
            tools::start();
            log::warn!("TESTING BUILD: every standout counts as found");
        }
        kits::start(host);
        log::info!("loaded: {} standouts", catalog::standouts().len());
        Ok(Self::default())
    }

    #[cfg(feature = "debug-tools")]
    fn shutdown(&mut self, _: Host) {
        self.tools.shutdown();
    }

    #[cfg_attr(not(feature = "debug-tools"), allow(unused_variables))]
    fn tick(&mut self, natives: NativeInvoker<'_>, dt_seconds: f64) {
        #[cfg(feature = "debug-tools")]
        {
            self.tools.tick(natives, dt_seconds);
            if self.tools.take_reload() && tools::load_standouts() {
                log::info!("now {} standouts", catalog::standouts().len());
                self.kits.start_over();
            }
        }
        self.kits.tick(natives);
    }
}

/// The tools' hotkeys.
#[cfg(feature = "debug-tools")]
impl KeyboardPlugin for StandoutCustoms {
    fn key(&mut self, host: Host, event: KeyEvent) {
        self.tools.key(host, event);
    }
}

/// The tools' menu and messages.
#[cfg(feature = "debug-tools")]
impl HudPlugin for StandoutCustoms {
    fn hud(&mut self, hud: &mut Hud<'_>) {
        self.tools.hud(hud);
    }
}

vise::plugin!(StandoutCustoms);
