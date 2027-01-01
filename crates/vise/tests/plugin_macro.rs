//! `plugin!` as another crate uses it: the entry points it exports, and that
//! it finds the callback traits the plugin implements.

#![allow(clippy::undocumented_unsafe_blocks)] // every unsafe call targets the fake host

use std::ffi::c_void;
use std::sync::Mutex;
use vise::{Host, KeyEvent, KeyboardPlugin, LogLevel, Plugin, PluginInfo, sys};

struct Typist;

impl Plugin for Typist {
    const INFO: PluginInfo = PluginInfo::new("Typist", "1", "tests");

    fn init(_: Host) -> vise::Result<Self> {
        Ok(Typist)
    }
}

impl KeyboardPlugin for Typist {
    fn key(&mut self, host: Host, event: KeyEvent) {
        host.log(LogLevel::Debug, format_args!("{:?}", event.key));
    }
}

vise::plugin!(Typist);

unsafe extern "C" {
    fn vise_plugin_init(
        host: *const sys::vise_host_api_v1,
        info: *mut sys::vise_plugin_info_v1,
    ) -> sys::vise_status_t;
    fn vise_plugin_shutdown(host: *const sys::vise_host_api_v1);
}

static LOG: Mutex<Vec<(i32, String)>> = Mutex::new(Vec::new());
static TICK: Mutex<Option<(sys::vise_tick_fn, usize)>> = Mutex::new(None);
static KEY: Mutex<Option<(sys::vise_key_fn, usize)>> = Mutex::new(None);

unsafe extern "C" fn log(_: *mut c_void, level: i32, line: sys::vise_str_view_t) {
    let line = String::from_utf8_lossy(unsafe { line.as_bytes() }).into_owned();
    LOG.lock().unwrap().push((level, line));
}

unsafe extern "C" fn has_everything(
    _: *mut c_void,
    _: sys::vise_str_view_t,
    out: *mut i32,
) -> sys::vise_status_t {
    unsafe { *out = 1 };
    sys::VISE_OK
}

unsafe extern "C" fn register_tick(
    _: *mut c_void,
    tick: sys::vise_tick_fn,
    user: *mut c_void,
    out: *mut sys::vise_handle_t,
) -> sys::vise_status_t {
    *TICK.lock().unwrap() = Some((tick, user as usize));
    unsafe { (*out).id = 1 };
    sys::VISE_OK
}

unsafe extern "C" fn register_key(
    _: *mut c_void,
    key: sys::vise_key_fn,
    user: *mut c_void,
    out: *mut sys::vise_handle_t,
) -> sys::vise_status_t {
    *KEY.lock().unwrap() = Some((key, user as usize));
    unsafe { (*out).id = 2 };
    sys::VISE_OK
}

unsafe extern "C" fn register_hud(
    _: *mut c_void,
    _: sys::vise_hud_fn,
    _: *mut c_void,
    _: *mut sys::vise_handle_t,
) -> sys::vise_status_t {
    panic!("the plugin has no `HudPlugin`");
}

unsafe extern "C" fn unregister(_: *mut c_void, _: sys::vise_handle_t) -> sys::vise_status_t {
    sys::VISE_OK
}

#[test]
fn exports_a_plugin_with_the_callbacks_it_implements() {
    let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
    api.size = size_of::<sys::vise_host_api_v1>() as u32;
    api.abi_major = sys::VISE_ABI_MAJOR;
    api.abi_minor = sys::VISE_ABI_MINOR;
    api.log = Some(log);
    api.query_capability = Some(has_everything);
    api.register_tick = Some(register_tick);
    api.unregister_tick = Some(unregister);
    api.register_key = Some(register_key);
    api.unregister_key = Some(unregister);
    api.register_hud = Some(register_hud);
    api.unregister_hud = Some(unregister);
    let mut info: sys::vise_plugin_info_v1 = unsafe { std::mem::zeroed() };

    assert_eq!(unsafe { vise_plugin_init(&api, &mut info) }, sys::VISE_OK);
    assert_eq!(unsafe { info.name.as_bytes() }, b"Typist");
    let (key, user) = KEY
        .lock()
        .unwrap()
        .expect("the plugin implements KeyboardPlugin");
    unsafe { key.unwrap()(user as *mut c_void, 0x4D, 1, 0) };
    let (tick, user) = TICK.lock().unwrap().expect("every plugin has a tick");
    unsafe { tick.unwrap()(user as *mut c_void, 0.1) };
    unsafe { vise_plugin_shutdown(&api) };
    assert_eq!(
        *LOG.lock().unwrap(),
        [(sys::VISE_LOG_DEBUG, "Typist: Key(77)".to_string())]
    );
}
