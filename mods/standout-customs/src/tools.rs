//! The debug tools (`debug-tools` builds only). They save the game's tables with
//! the standouts file they give, and help find out why a kit isn't right. Files
//! are written to `standout-customs/` in the game's working directory.
//!
//! - Ctrl+Shift+J: save the game's tables and `standouts.toml` (see `dump`).
//!   Read-only.
//! - Ctrl+Shift+D: save what the game reports about the current vehicle's
//!   parts, and which of a standout's are missing. Read-only.
//! - Ctrl+Shift+M: preset menu. Lists the vehicle's presets; Enter toggles
//!   one on the car, Backspace returns to the parts it had when the menu
//!   opened. This CHANGES the vehicle.
//! - Ctrl+Shift+L: load the player's `standouts.toml` again.

use crate::car::GameCar;
use crate::dump::{Dump, Outcome};
use crate::game::Game;
use crate::menu::{Menu, Row};
use crate::report::{self, Report};
use crate::{catalog, standouts_file};
use std::path::PathBuf;
use vise::{
    Color, Error, Host, Hotkey, Hud, Key, KeyEvent, NativeHandle, NativeInvoker, Result, TextAlign,
};

/// Logged at startup.
const HELP: &str = "debug tools on. Anywhere: Ctrl+Shift+J save the game's tables and \
    standouts.toml, Ctrl+Shift+L load standout-customs/standouts.toml again. \
    In a vehicle: Ctrl+Shift+D save its parts, Ctrl+Shift+M preset menu.";

const DUMP_KEY: Hotkey = Hotkey::ctrl_shift(Key::J);
const REPORT_KEY: Hotkey = Hotkey::ctrl_shift(Key::D);
const MENU_KEY: Hotkey = Hotkey::ctrl_shift(Key::M);
const RELOAD_KEY: Hotkey = Hotkey::ctrl_shift(Key::L);
/// How long a dump's message stays on screen.
const MESSAGE_SECONDS: f64 = 12.0;

/// Sets the tools up as the plugin loads.
pub fn start() {
    log::info!("{HELP}");
    load_standouts();
}

/// Reads the player's standouts file again; whether its standouts are in use.
pub fn load_standouts() -> bool {
    match standouts_file::load() {
        Ok(notes) => {
            for note in notes {
                log::warn!("standouts.toml: {note}");
            }
            true
        }
        Err(why) => {
            log::error!("standouts file not read, those in use stay: {why}");
            false
        }
    }
}

#[derive(Debug, Default)]
pub struct Tools {
    dump_requested: bool,
    dump: Dump,
    /// On screen while `message_left` seconds run.
    message: String,
    message_left: f64,
    report_requested: bool,
    menu_requested: bool,
    /// With the vehicle it changes.
    menu: Option<(Menu, NativeHandle)>,
    /// The plugin is to read the standouts file again on its next tick
    /// ([`Tools::take_reload`]).
    reload_requested: bool,
}

impl Tools {
    pub fn key(&mut self, host: Host, event: KeyEvent) {
        // A VISE menu or other VISE UI has the keyboard.
        if host.is_menu_open().unwrap_or(false) {
            return;
        }
        if let Some((menu, _)) = self.menu.as_mut() {
            if menu.key(event) {
                return;
            }
        }
        for (key, requested) in [
            (DUMP_KEY, &mut self.dump_requested),
            (REPORT_KEY, &mut self.report_requested),
            (MENU_KEY, &mut self.menu_requested),
            (RELOAD_KEY, &mut self.reload_requested),
        ] {
            *requested |= event.is(key) && !event.repeat();
        }
    }

    /// Whether the standouts file is to be read again, since the last call.
    pub fn take_reload(&mut self) -> bool {
        std::mem::take(&mut self.reload_requested)
    }

    /// Runs the tools' per-frame work.
    pub fn tick(&mut self, natives: NativeInvoker<'_>, dt_seconds: f64) {
        let game = Game::new(natives);
        self.step_dump(natives.host(), dt_seconds);
        if std::mem::take(&mut self.menu_requested) {
            self.on_menu_key(game);
        }
        self.step_menu(game, dt_seconds);

        if std::mem::take(&mut self.report_requested) {
            if self.menu.as_ref().is_some_and(|(menu, _)| menu.busy()) {
                log::info!("the car is being changed; its parts are not saved");
            } else {
                save_report(game);
            }
        }
    }

    pub fn hud(&self, hud: &mut Hud<'_>) {
        if let Some((menu, _)) = &self.menu {
            menu.draw(hud);
        } else if self.message_left > 0.0 {
            for (row, line) in (0u8..).zip(self.message.lines()) {
                let at = (24.0, 24.0 + 24.0 * f32::from(row));
                hud.text(at, line, 1.0, Color::WHITE, TextAlign::Left);
            }
        }
    }

    fn step_dump(&mut self, host: Host, dt_seconds: f64) {
        self.message_left = (self.message_left - dt_seconds).max(0.0);
        if std::mem::take(&mut self.dump_requested) {
            let started = self.dump.start(host);
            self.show(started);
        }
        if let Some(outcome) = self.dump.finished() {
            self.show(outcome);
        }
    }

    fn show(&mut self, outcome: Outcome) {
        self.message = match outcome {
            Ok(text) => {
                log::info!("dump: {text}");
                format!("standout-customs: {text}")
            }
            Err(why) => {
                log::error!("dump: not saved: {why}");
                format!("standout-customs: not saved: {why}")
            }
        };
        self.message_left = MESSAGE_SECONDS;
    }

    /// The plugin is stopping: ends a dump, unsaved.
    pub fn shutdown(&mut self) {
        self.dump.stop();
    }

    fn on_menu_key(&mut self, game: Game<'_>) {
        if let Some((menu, _)) = self.menu.as_mut() {
            menu.close();
            if menu.busy() {
                log::info!("preset menu closes once the car's parts are changed");
            }
            return;
        }
        match open_menu(game) {
            Ok(menu) => {
                log::info!("preset menu opened; stay parked while using it");
                self.menu = Some(menu);
            }
            Err(why) => log::warn!("menu not opened: {why}"),
        }
    }

    fn step_menu(&mut self, game: Game<'_>, dt_seconds: f64) {
        let Some((menu, vehicle)) = self.menu.as_mut() else {
            return;
        };
        let vehicle = *vehicle;
        match menu.step(&mut GameCar { game, vehicle }, dt_seconds) {
            Ok(Some(line)) => log::info!("menu: {line}"),
            Ok(None) => {}
            Err(err) => log::error!("menu: {err}"),
        }
        if let Some(state) = menu.closed() {
            self.menu = None;
            log::info!("preset menu closed; {state}");
        }
    }
}

/// Saves what the game says of the player's vehicle.
fn save_report(game: Game<'_>) {
    let saved = report::build(&game).and_then(|report| {
        let path = write_report(&report).map_err(Error::msg)?;
        Ok(format!("{} -> {}", report.summary, path.display()))
    });
    match saved {
        Ok(line) => log::info!("{line}"),
        Err(why) => log::warn!("the car's parts not saved: {why}"),
    }
}

/// Builds the menu for the player's vehicle, or says why not.
fn open_menu(game: Game<'_>) -> Result<(Menu, NativeHandle)> {
    let vehicle = game.players_vehicle()?;
    let installed = game.mod_items_on(vehicle)?;
    if installed.is_empty() {
        // Going back to no parts would strip the car.
        return Err(Error::msg("the game lists no parts on this vehicle"));
    }
    let mut presets = game.shop_presets(vehicle)?;
    presets.retain(|&p| p != 0);
    if presets.is_empty() {
        return Err(Error::msg("the game lists no presets for this vehicle"));
    }
    let rows = presets
        .into_iter()
        .map(|preset| Row {
            preset,
            name: preset_name(preset),
        })
        .collect();
    let item = game.current_vehicle_item(vehicle)?;
    let name = car_name(item).unwrap_or("this car");
    log::info!(
        "presets of {name} (vehicle item {item:#010x}, model {:#018x})",
        game.entity_model(vehicle)?
    );
    let title = format!("Presets: {name}");
    Ok((Menu::new(title, installed, rows), vehicle))
}

/// The name of the standout a preset is, if it is one.
fn preset_name(preset: u32) -> Option<String> {
    let standout = catalog::standouts().iter().find(|s| s.preset == preset);
    standout.map(|s| s.name.to_string())
}

/// The name of the car whose vehicle item is `item`, if it has standouts.
fn car_name(item: u32) -> Option<&'static str> {
    let mut standouts = catalog::standouts().iter();
    let its = standouts.find(|s| vise::joaat(&format!("{}_base_spec", s.model)) == item);
    its.map(|s| s.car)
}

/// Writes `report` to a file of its own.
fn write_report(report: &Report) -> std::io::Result<PathBuf> {
    let dir = standouts_file::dir();
    std::fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = dir.join(format!("car-{stamp}.txt"));
    std::fs::write(&path, format!("{}\n{}", report.summary, report.text))?;
    Ok(path)
}
