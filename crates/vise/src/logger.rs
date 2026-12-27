//! The `log` crate's macros, written to `vise.log` (feature `log`).

use crate::{Host, LogLevel};
use std::sync::OnceLock;

/// The plugin's [`Host`], once it has been loaded. A plugin DLL has its own
/// copy of `log`, and of this, so plugins do not share a logger.
struct Logger(OnceLock<Host>);

static LOGGER: Logger = Logger(OnceLock::new());

/// Sends `log`'s records to `host` from now on, at every level: VISE drops
/// those below its own ([`LogLevel`]), and the plugin may set a higher one
/// with `log::set_max_level`. A logger the plugin has set itself is left alone.
///
/// Only the first call does anything. A plugin loaded again has the same
/// [`Host`], which then reaches VISE again.
pub(crate) fn install(host: Host) {
    if LOGGER.0.set(host).is_ok() && log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Trace);
    }
}

impl log::Log for Logger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let Some(host) = self.0.get() else { return };
        let level = match record.level() {
            log::Level::Error => LogLevel::Error,
            log::Level::Warn => LogLevel::Warn,
            log::Level::Info => LogLevel::Info,
            log::Level::Debug => LogLevel::Debug,
            log::Level::Trace => LogLevel::Trace,
        };
        host.log(level, record.args());
    }

    /// VISE writes its log on a thread of its own.
    fn flush(&self) {}
}
