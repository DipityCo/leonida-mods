//! The `log` feature: `log`'s macros reach `vise.log` with no setup.

#![allow(clippy::undocumented_unsafe_blocks)] // every unsafe call targets the fake host

use std::ffi::c_void;
use std::sync::Mutex;
use vise::{Host, Plugin, PluginInfo, sys};

struct Talker;

impl Plugin for Talker {
    const INFO: PluginInfo = PluginInfo::new("Talker", "1", "tests");

    fn init(_: Host) -> vise::Result<Self> {
        log::info!("init {}", 1);
        Ok(Talker)
    }

    fn shutdown(&mut self, _: Host) {
        log::info!("shutdown");
    }
}

vise::plugin!(Talker);

unsafe extern "C" {
    fn vise_plugin_init(
        host: *const sys::vise_host_api_v1,
        info: *mut sys::vise_plugin_info_v1,
    ) -> sys::vise_status_t;
    fn vise_plugin_shutdown(host: *const sys::vise_host_api_v1);
}

static LOG: Mutex<Vec<(i32, String)>> = Mutex::new(Vec::new());

unsafe extern "C" fn log_line(_: *mut c_void, level: i32, line: sys::vise_str_view_t) {
    let line = String::from_utf8_lossy(unsafe { line.as_bytes() }).into_owned();
    LOG.lock().unwrap().push((level, line));
}

unsafe extern "C" fn register_tick(
    _: *mut c_void,
    _: sys::vise_tick_fn,
    _: *mut c_void,
    out: *mut sys::vise_handle_t,
) -> sys::vise_status_t {
    unsafe { (*out).id = 1 };
    sys::VISE_OK
}

unsafe extern "C" fn unregister_tick(_: *mut c_void, _: sys::vise_handle_t) -> sys::vise_status_t {
    sys::VISE_OK
}

fn logged() -> Vec<(i32, String)> {
    std::mem::take(&mut *LOG.lock().unwrap())
}

fn line(level: i32, text: &str) -> (i32, String) {
    (level, text.to_string())
}

#[test]
fn the_log_macros_reach_vise_while_the_plugin_is_loaded() {
    let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
    api.size = size_of::<sys::vise_host_api_v1>() as u32;
    api.abi_major = sys::VISE_ABI_MAJOR;
    api.abi_minor = sys::VISE_ABI_MINOR;
    api.log = Some(log_line);
    api.register_tick = Some(register_tick);
    api.unregister_tick = Some(unregister_tick);
    let mut info: sys::vise_plugin_info_v1 = unsafe { std::mem::zeroed() };

    log::error!("not loaded yet");
    assert_eq!(logged(), []);

    assert_eq!(unsafe { vise_plugin_init(&api, &mut info) }, sys::VISE_OK);
    assert_eq!(logged(), [line(sys::VISE_LOG_INFO, "Talker: init 1")]);

    // No `Host` at hand, on a thread that is not VISE's.
    std::thread::spawn(|| {
        log::error!("e");
        log::warn!("w");
        log::debug!("d {}", 2);
        log::trace!("t");
    })
    .join()
    .unwrap();
    assert_eq!(
        logged(),
        [
            line(sys::VISE_LOG_ERROR, "Talker: e"),
            line(sys::VISE_LOG_WARN, "Talker: w"),
            line(sys::VISE_LOG_DEBUG, "Talker: d 2"),
            line(sys::VISE_LOG_TRACE, "Talker: t"),
        ]
    );

    unsafe { vise_plugin_shutdown(&api) };
    assert_eq!(logged(), [line(sys::VISE_LOG_INFO, "Talker: shutdown")]);
    log::error!("too late");
    assert_eq!(logged(), []);

    // Loaded again, with the level the plugin has chosen since.
    log::set_max_level(log::LevelFilter::Info);
    assert_eq!(unsafe { vise_plugin_init(&api, &mut info) }, sys::VISE_OK);
    log::debug!("filtered out");
    log::info!("back");
    assert_eq!(
        logged(),
        [
            line(sys::VISE_LOG_INFO, "Talker: init 1"),
            line(sys::VISE_LOG_INFO, "Talker: back"),
        ]
    );
    unsafe { vise_plugin_shutdown(&api) };
}
