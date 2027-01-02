//! Drives `init` / `shutdown` against an in-process fake host table.

#![allow(clippy::undocumented_unsafe_blocks)] // every unsafe call here targets the fake host

use super::*;
use crate::{Color, Rect, TextAlign};
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Default)]
struct FakeHost {
    logs: Mutex<Vec<String>>,
    tick: Mutex<Option<(sys::vise_tick_fn, usize)>>,
    key: Mutex<Option<(sys::vise_key_fn, usize)>>,
    hud: Mutex<Option<(sys::vise_hud_fn, usize)>>,
    unregistered: AtomicU32,
}

impl FakeHost {
    fn table(&self) -> sys::vise_host_api_v1 {
        // SAFETY: every field is a nullable pointer or integer; all-zero is
        // a valid empty table that is filled in below.
        let mut api: sys::vise_host_api_v1 = unsafe { std::mem::zeroed() };
        api.size = size_of::<sys::vise_host_api_v1>() as u32;
        api.abi_major = sys::VISE_ABI_MAJOR;
        api.abi_minor = sys::VISE_ABI_MINOR;
        api.ctx = std::ptr::from_ref(self).cast_mut().cast();
        api.log = Some(log);
        api.register_tick = Some(register_tick);
        api.unregister_tick = Some(unregister_tick);
        api
    }

    fn table_with_keyboard(&self) -> sys::vise_host_api_v1 {
        let mut api = self.table();
        api.query_capability = Some(query_capability);
        api.register_key = Some(register_key);
        api.unregister_key = Some(unregister_tick);
        api
    }

    fn table_with_hud(&self) -> sys::vise_host_api_v1 {
        let mut api = self.table();
        api.query_capability = Some(query_capability);
        api.register_hud = Some(register_hud);
        api.unregister_hud = Some(unregister_tick);
        api
    }

    fn fire_hud(&self, draw: &sys::vise_draw_api_v1) {
        let (f, user) = self.hud.lock().unwrap().expect("hud registered");
        // SAFETY: calling the plugin's registered callback the way VISE would.
        unsafe { f.unwrap()(user as *mut c_void, draw) }
    }

    fn fire_key(&self, vk: u32, down: bool, mods: u32) {
        let (f, user) = self.key.lock().unwrap().expect("key registered");
        // SAFETY: calling the plugin's registered callback the way VISE would.
        unsafe { f.unwrap()(user as *mut c_void, vk, i32::from(down), mods) }
    }

    fn fire_tick(&self, dt: f64) {
        let (f, user) = self.tick.lock().unwrap().expect("tick registered");
        // SAFETY: calling the plugin's registered callback the way VISE would.
        unsafe { f.unwrap()(user as *mut c_void, dt) }
    }

    fn logs(&self) -> Vec<String> {
        self.logs.lock().unwrap().clone()
    }
}

fn fake(ctx: *mut c_void) -> &'static FakeHost {
    // SAFETY: tests keep the FakeHost alive for every call through the table.
    unsafe { &*ctx.cast::<FakeHost>() }
}

unsafe extern "C" fn log(ctx: *mut c_void, _: sys::vise_log_level_t, msg: sys::vise_str_view_t) {
    // SAFETY: the plugin passes a valid view for the duration of the call.
    let bytes = unsafe { msg.as_bytes() };
    fake(ctx)
        .logs
        .lock()
        .unwrap()
        .push(String::from_utf8_lossy(bytes).into_owned());
}

unsafe extern "C" fn register_tick(
    ctx: *mut c_void,
    f: sys::vise_tick_fn,
    user: *mut c_void,
    out: *mut sys::vise_handle_t,
) -> sys::vise_status_t {
    *fake(ctx).tick.lock().unwrap() = Some((f, user as usize));
    // SAFETY: the plugin passes a valid out-pointer.
    unsafe {
        out.write(sys::vise_handle_t {
            id: 7,
            generation: 1,
        })
    };
    sys::VISE_OK
}

unsafe extern "C" fn unregister_tick(
    ctx: *mut c_void,
    handle: sys::vise_handle_t,
) -> sys::vise_status_t {
    assert_eq!(
        handle,
        sys::vise_handle_t {
            id: 7,
            generation: 1
        }
    );
    fake(ctx).unregistered.fetch_add(1, Ordering::SeqCst);
    sys::VISE_OK
}

unsafe extern "C" fn query_capability(
    _: *mut c_void,
    name: sys::vise_str_view_t,
    out: *mut i32,
) -> sys::vise_status_t {
    // SAFETY: the plugin passes a valid view and out-pointer.
    let name = unsafe { name.as_bytes() };
    unsafe { out.write(i32::from(name == b"keyboard" || name == b"overlay_draw")) };
    sys::VISE_OK
}

unsafe extern "C" fn register_key(
    ctx: *mut c_void,
    f: sys::vise_key_fn,
    user: *mut c_void,
    out: *mut sys::vise_handle_t,
) -> sys::vise_status_t {
    *fake(ctx).key.lock().unwrap() = Some((f, user as usize));
    // Same handle as the tick so the shared unregister stub accepts it.
    unsafe {
        out.write(sys::vise_handle_t {
            id: 7,
            generation: 1,
        })
    };
    sys::VISE_OK
}

fn empty_info() -> sys::vise_plugin_info_v1 {
    sys::vise_plugin_info_v1 {
        size: 0,
        abi_major: 0,
        abi_minor: 0,
        name: Default::default(),
        version: Default::default(),
        author: Default::default(),
    }
}

struct Counter {
    ticks: u32,
}

impl Plugin for Counter {
    const INFO: PluginInfo = PluginInfo::new("Counter", "1.2.3", "tests");

    fn init(host: Host) -> Result<Self> {
        host.log(LogLevel::Info, "init");
        Ok(Counter { ticks: 0 })
    }

    fn tick(&mut self, natives: NativeInvoker<'_>, dt: f64) -> Result<()> {
        self.ticks += 1;
        natives
            .host()
            .log(LogLevel::Info, format_args!("tick {} {dt}", self.ticks));
        Ok(())
    }

    fn shutdown(&mut self, host: Host) {
        host.log(
            LogLevel::Info,
            format_args!("shutdown after {}", self.ticks),
        );
    }
}

#[test]
fn lifecycle() {
    static SLOT: Slot<Counter> = crate::__slot!(Counter);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = fake.table();
    let mut info = empty_info();

    // SAFETY: `api` and `info` outlive every call below.
    let status = unsafe { init(&SLOT, &api, &mut info) };
    assert_eq!(status, sys::VISE_OK);
    assert_eq!(info.size as usize, size_of::<sys::vise_plugin_info_v1>());
    assert_eq!(
        (info.abi_major, info.abi_minor),
        (sys::VISE_ABI_MAJOR, sys::VISE_ABI_MINOR)
    );
    // SAFETY: the views point at 'static strings.
    unsafe {
        assert_eq!(info.name.as_bytes(), b"Counter");
        assert_eq!(info.version.as_bytes(), b"1.2.3");
    }

    // A second session in the same module is refused.
    // SAFETY: as above.
    assert_eq!(
        unsafe { init(&SLOT, &api, &mut info) },
        sys::VISE_ERR_ALREADY_REGISTERED
    );

    fake.fire_tick(0.25);
    fake.fire_tick(0.5);

    // Shutdown with a different table is ignored.
    let other = fake.table();
    // SAFETY: as above.
    unsafe { shutdown(&SLOT, &other) };
    assert_eq!(fake.unregistered.load(Ordering::SeqCst), 0);

    // SAFETY: as above.
    unsafe { shutdown(&SLOT, &api) };
    assert_eq!(fake.unregistered.load(Ordering::SeqCst), 1);

    // A tick that races shutdown finds no plugin and does nothing.
    fake.fire_tick(1.0);
    assert!(SLOT.host.has_stopped(), "a hook that does only forwards");

    assert_eq!(
        fake.logs(),
        [
            "Counter: init",
            "Counter: tick 1 0.25",
            "Counter: tick 2 0.5",
            "Counter: shutdown after 2"
        ]
    );
}

/// Panics in the callback it is named after, and logs the others.
struct Panicky(&'static str);

impl Panicky {
    fn called(&self, host: Host, callback: &str) {
        assert_ne!(callback, self.0);
        host.log(LogLevel::Info, callback);
    }
}

static PANICS_IN: Mutex<&str> = Mutex::new("");

impl Plugin for Panicky {
    const INFO: PluginInfo = PluginInfo::new("Panicky", "0", "tests");

    fn init(_: Host) -> Result<Self> {
        Ok(Panicky(*PANICS_IN.lock().unwrap()))
    }

    fn tick(&mut self, natives: NativeInvoker<'_>, _: f64) -> Result<()> {
        self.called(natives.host(), "tick");
        Ok(())
    }

    fn shutdown(&mut self, host: Host) {
        host.log(LogLevel::Info, "shutdown");
    }
}

impl KeyboardPlugin for Panicky {
    fn key(&mut self, host: Host, _: KeyEvent) {
        self.called(host, "key");
    }
}

static PAINTED: Mutex<usize> = Mutex::new(0);

impl HudPlugin for Panicky {
    fn hud(&mut self, hud: &mut Hud<'_>) {
        hud.rect(Rect::new(0.0, 0.0, 1.0, 1.0), Color::WHITE);
        assert_ne!(self.0, "hud");
        *PAINTED.lock().unwrap() += 1;
    }
}

#[test]
fn a_panic_in_any_callback_stops_the_plugin() {
    static SLOT: Slot<Panicky> = crate::__slot!(Panicky);
    for (callback, before, frames) in [("key", &[][..], 1), ("tick", &["key"], 1), ("hud", &[], 0)]
    {
        *PANICS_IN.lock().unwrap() = callback;
        *PAINTED.lock().unwrap() = 0;
        let fake = Box::leak(Box::new(FakeHost::default()));
        let mut api = fake.table_with_keyboard();
        api.register_hud = Some(register_hud);
        api.unregister_hud = Some(unregister_tick);
        let mut info = empty_info();
        let calls = Mutex::new(Vec::new());
        let draw = recording_draw(&calls);

        // SAFETY: `api` and `info` outlive every call below.
        assert_eq!(unsafe { init(&SLOT, &api, &mut info) }, sys::VISE_OK);
        for _ in 0..2 {
            fake.fire_hud(&draw);
            fake.fire_key(u32::from(b'A'), true, 0);
            fake.fire_tick(0.1);
        }
        {
            // While a tick holds the plugin, its last frame would be drawn again.
            let _busy = SLOT.lock();
            fake.fire_hud(&draw);
        }
        // SAFETY: as above.
        unsafe { shutdown(&SLOT, &api) };

        let logs = fake.logs();
        let (stopped, others): (Vec<_>, Vec<_>) =
            logs.iter().partition(|line| line.contains("stopped"));
        let start = format!("Panicky: stopped: panic in {callback}: ");
        assert!(
            stopped.len() == 1 && stopped[0].starts_with(&start),
            "{logs:?}"
        );
        let expected = before.iter().chain(&["shutdown"]);
        let expected: Vec<_> = expected.map(|line| format!("Panicky: {line}")).collect();
        assert_eq!(others, expected.iter().collect::<Vec<_>>());
        assert_eq!(*PAINTED.lock().unwrap(), frames);
        let drawn = calls.lock().unwrap().len();
        assert_eq!(drawn, frames, "nothing half drawn, or again once stopped");
    }
}

struct Failing;

impl Plugin for Failing {
    const INFO: PluginInfo = PluginInfo::new("Failing", "0", "tests");

    fn init(_: Host) -> Result<Self> {
        Ok(Failing)
    }

    fn tick(&mut self, _: NativeInvoker<'_>, _: f64) -> Result<()> {
        Err(Error::NotFound)
    }

    fn shutdown(&mut self, host: Host) {
        host.log(LogLevel::Info, "shutdown");
    }
}

impl KeyboardPlugin for Failing {
    fn key(&mut self, host: Host, _: KeyEvent) {
        host.log(LogLevel::Info, "key");
    }
}

#[test]
fn an_error_in_a_tick_stops_the_plugin() {
    static SLOT: Slot<Failing> = crate::__slot!(Failing);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = fake.table_with_keyboard();
    let mut info = empty_info();

    // SAFETY: `api` and `info` outlive every call below.
    assert_eq!(unsafe { init(&SLOT, &api, &mut info) }, sys::VISE_OK);
    fake.fire_key(u32::from(b'A'), true, 0);
    fake.fire_tick(0.1);
    fake.fire_key(u32::from(b'A'), true, 0);
    fake.fire_tick(0.1);
    // SAFETY: as above.
    unsafe { shutdown(&SLOT, &api) };
    assert_eq!(
        fake.logs(),
        [
            "Failing: key",
            "Failing: stopped: not_found",
            "Failing: shutdown"
        ]
    );
}

struct Refuses;

impl Plugin for Refuses {
    const INFO: PluginInfo = PluginInfo::new("Refuses", "0", "tests");

    fn init(_: Host) -> Result<Self> {
        Err(Error::NotSupported)
    }
}

#[test]
fn init_error_is_reported() {
    static SLOT: Slot<Refuses> = crate::__slot!(Refuses);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = fake.table();
    let mut info = empty_info();

    // SAFETY: `api` and `info` outlive the call.
    assert_eq!(
        unsafe { init(&SLOT, &api, &mut info) },
        sys::VISE_ERR_NOT_SUPPORTED
    );
    assert!(fake.tick.lock().unwrap().is_none());
    assert_eq!(fake.logs(), ["Refuses: init failed: not_supported"]);
    assert!(!SLOT.host.holds(&api), "its table may go now");
}

#[test]
fn old_host_is_rejected() {
    static SLOT: Slot<Counter> = crate::__slot!(Counter);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let mut api = fake.table();
    api.abi_minor = sys::VISE_ABI_MINOR - 1;
    let mut info = empty_info();

    // SAFETY: `api` and `info` outlive the call.
    assert_eq!(
        unsafe { init(&SLOT, &api, &mut info) },
        sys::VISE_ERR_ABI_MISMATCH
    );
    // SAFETY: null is allowed.
    assert_eq!(
        unsafe { init(&SLOT, std::ptr::null(), &mut info) },
        sys::VISE_ERR_ABI_MISMATCH
    );
}

struct Keys;

impl Plugin for Keys {
    const INFO: PluginInfo = PluginInfo::new("Keys", "0", "tests");

    fn init(_: Host) -> Result<Self> {
        Ok(Keys)
    }
}

impl KeyboardPlugin for Keys {
    fn key(&mut self, host: Host, event: KeyEvent) {
        let hit = event.is(crate::Hotkey::ctrl_shift(Key::D));
        host.log(LogLevel::Info, format_args!("key {} {hit}", event.key.0));
    }
}

#[test]
fn keys_are_delivered_and_unregistered() {
    static SLOT: Slot<Keys> = crate::__slot!(Keys);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = fake.table_with_keyboard();
    let mut info = empty_info();

    assert_eq!(unsafe { init(&SLOT, &api, &mut info) }, sys::VISE_OK);
    let ctrl_shift = sys::VISE_KEY_MOD_CTRL | sys::VISE_KEY_MOD_SHIFT;
    fake.fire_key(u32::from(b'D'), true, ctrl_shift);
    fake.fire_key(u32::from(b'D'), true, ctrl_shift | sys::VISE_KEY_MOD_REPEAT);
    fake.fire_key(u32::from(b'D'), true, sys::VISE_KEY_MOD_CTRL);
    fake.fire_tick(0.1);
    unsafe { shutdown(&SLOT, &api) };

    // Tick and key both unregistered.
    assert_eq!(fake.unregistered.load(Ordering::SeqCst), 2);
    assert_eq!(
        fake.logs(),
        [
            "Keys: key 68 true",
            "Keys: key 68 false",
            "Keys: key 68 false"
        ]
    );
}

#[test]
fn keys_wait_for_the_next_tick_without_blocking() {
    static SLOT: Slot<Keys> = crate::__slot!(Keys);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = fake.table_with_keyboard();
    let mut info = empty_info();

    assert_eq!(unsafe { init(&SLOT, &api, &mut info) }, sys::VISE_OK);
    {
        // A tick in progress holds the plugin; the key must not block.
        let _busy = SLOT.lock();
        (0..100).for_each(|vk| fake.fire_key(vk, true, 0));
    }
    assert!(fake.logs().is_empty());
    fake.fire_key(100, true, 0);
    assert!(fake.logs().is_empty(), "not even once it is free");
    fake.fire_tick(0.1);
    fake.fire_tick(0.1);
    unsafe { shutdown(&SLOT, &api) };
    let all: Vec<_> = (0..=100)
        .map(|vk| format!("Keys: key {vk} false"))
        .collect();
    assert_eq!(fake.logs(), all);
}

#[test]
fn callbacks_come_with_their_traits() {
    static SLOT: Slot<Counter> = crate::__slot!(Counter);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let mut api = fake.table_with_keyboard();
    api.register_hud = Some(register_hud);
    let mut info = empty_info();

    assert_eq!(unsafe { init(&SLOT, &api, &mut info) }, sys::VISE_OK);
    assert!(fake.key.lock().unwrap().is_none());
    assert!(fake.hud.lock().unwrap().is_none());
    unsafe { shutdown(&SLOT, &api) };

    static KEYS: Slot<Keys> = crate::__slot!(Keys);
    assert!(KEYS.key.is_some() && KEYS.hud.is_none());
    static PAINTER: Slot<Painter> = crate::__slot!(Painter);
    assert!(PAINTER.key.is_none() && PAINTER.hud.is_some());
}

#[test]
fn a_host_without_keyboard_or_overlay_is_reported() {
    static KEYS: Slot<Keys> = crate::__slot!(Keys);
    static PAINTER: Slot<Painter> = crate::__slot!(Painter);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = fake.table();
    let mut info = empty_info();

    assert_eq!(unsafe { init(&KEYS, &api, &mut info) }, sys::VISE_OK);
    unsafe { shutdown(&KEYS, &api) };
    assert_eq!(unsafe { init(&PAINTER, &api, &mut info) }, sys::VISE_OK);
    unsafe { shutdown(&PAINTER, &api) };
    assert_eq!(
        fake.logs(),
        [
            "Keys: no keyboard input: not_supported",
            "Painter: no overlay: not_supported"
        ]
    );
}

/// Keeps its `Host` where a detour or another thread would.
struct Hoarder {
    host: Host,
}

static HOARDED: Mutex<Option<Host>> = Mutex::new(None);

impl Plugin for Hoarder {
    const INFO: PluginInfo = PluginInfo::new("Hoarder", "0", "tests");

    fn init(host: Host) -> Result<Self> {
        *HOARDED.lock().unwrap() = Some(host);
        Ok(Hoarder { host })
    }
}

impl Drop for Hoarder {
    fn drop(&mut self) {
        self.host.log(LogLevel::Info, "dropped");
    }
}

#[test]
fn a_host_kept_past_shutdown_fails() {
    static SLOT: Slot<Hoarder> = crate::__slot!(Hoarder);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = Box::new(fake.table());
    let mut info = empty_info();

    assert_eq!(unsafe { init(&SLOT, &*api, &mut info) }, sys::VISE_OK);
    unsafe { shutdown(&SLOT, &*api) };
    // As VISE may.
    drop(api);
    let host = HOARDED.lock().unwrap().unwrap();
    host.log(LogLevel::Info, "too late");
    assert_eq!(host.is_menu_open(), Err(Error::Unavailable));
    assert_eq!(fake.logs(), ["Hoarder: dropped"]);

    // Started again, by a table elsewhere, it reaches that one.
    let again = fake.table();
    assert_eq!(unsafe { init(&SLOT, &again, &mut info) }, sys::VISE_OK);
    host.log(LogLevel::Info, "back");
    assert_eq!(fake.logs().last().unwrap(), "Hoarder: back");
    unsafe { shutdown(&SLOT, &again) };
}

unsafe extern "C" fn register_hud(
    ctx: *mut c_void,
    f: sys::vise_hud_fn,
    user: *mut c_void,
    out: *mut sys::vise_handle_t,
) -> sys::vise_status_t {
    *fake(ctx).hud.lock().unwrap() = Some((f, user as usize));
    unsafe {
        out.write(sys::vise_handle_t {
            id: 7,
            generation: 1,
        })
    };
    sys::VISE_OK
}

/// A draw table whose `ctx` is a `Mutex<Vec<String>>` of calls.
fn recording_draw(calls: &Mutex<Vec<String>>) -> sys::vise_draw_api_v1 {
    unsafe extern "C" fn rect(
        ctx: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
        rounding: f32,
    ) {
        let calls = unsafe { &*ctx.cast::<Mutex<Vec<String>>>() };
        let call = format!("rect {x} {y} {w} {h} r{rounding}");
        calls.lock().unwrap().push(call);
    }
    unsafe extern "C" fn outline(
        ctx: *mut c_void,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
        rounding: f32,
        thickness: f32,
    ) {
        let calls = unsafe { &*ctx.cast::<Mutex<Vec<String>>>() };
        let call = format!("outline {x} {y} {w} {h} r{rounding} t{thickness}");
        calls.lock().unwrap().push(call);
    }
    unsafe extern "C" fn text(
        ctx: *mut c_void,
        x: f32,
        y: f32,
        text: sys::vise_str_view_t,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
        _: f32,
        _: i32,
    ) {
        let calls = unsafe { &*ctx.cast::<Mutex<Vec<String>>>() };
        let text = String::from_utf8_lossy(unsafe { text.as_bytes() }).into_owned();
        calls.lock().unwrap().push(format!("text {x} {y} {text}"));
    }
    let mut api: sys::vise_draw_api_v1 = unsafe { std::mem::zeroed() };
    api.size = size_of::<sys::vise_draw_api_v1>() as u32;
    api.ctx = std::ptr::from_ref(calls).cast_mut().cast();
    api.viewport_width = 1920.0;
    api.viewport_height = 1080.0;
    api.draw_rect = Some(rect);
    api.draw_rect_outline = Some(outline);
    api.draw_text = Some(text);
    api
}

struct Painter {
    frame: u32,
}

impl Plugin for Painter {
    const INFO: PluginInfo = PluginInfo::new("Painter", "0", "tests");

    fn init(_: Host) -> Result<Self> {
        Ok(Painter { frame: 0 })
    }
}

impl HudPlugin for Painter {
    fn hud(&mut self, hud: &mut Hud<'_>) {
        let (w, _) = hud.viewport();
        let bar = Rect::new(w - 10.0, 5.0, 10.0, 20.0);
        hud.rect(bar.rounded(3.0), Color::WHITE);
        hud.outline(bar, Color::WHITE, 2.0);
        let text = format!("frame {}", self.frame);
        hud.text((1.0, 2.0), &text, 1.0, Color::WHITE, TextAlign::Left);
        assert_eq!(hud.measure(&text, 1.0), None, "this host cannot measure");
        self.frame += 1;
    }
}

#[test]
fn hud_draws_and_replays_while_busy() {
    static SLOT: Slot<Painter> = crate::__slot!(Painter);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = fake.table_with_hud();
    let mut info = empty_info();
    let calls = Mutex::new(Vec::new());
    let draw = recording_draw(&calls);

    assert_eq!(unsafe { init(&SLOT, &api, &mut info) }, sys::VISE_OK);
    fake.fire_hud(&draw);
    {
        // A tick in progress holds the plugin; the frame must not block.
        let _busy = SLOT.lock();
        fake.fire_hud(&draw);
    }
    fake.fire_hud(&draw);
    unsafe { shutdown(&SLOT, &api) };
    // A frame racing shutdown draws nothing.
    fake.fire_hud(&draw);

    assert_eq!(fake.unregistered.load(Ordering::SeqCst), 2, "tick and hud");
    assert_eq!(
        *calls.lock().unwrap(),
        [
            "rect 1910 5 10 20 r3",
            "outline 1910 5 10 20 r0 t2",
            "text 1 2 frame 0",
            "rect 1910 5 10 20 r3",
            "outline 1910 5 10 20 r0 t2",
            "text 1 2 frame 0",
            "rect 1910 5 10 20 r3",
            "outline 1910 5 10 20 r0 t2",
            "text 1 2 frame 1",
        ]
    );
}

/// As when a [`native_hook!`](crate::native_hook) panics in the middle of a tick.
#[test]
fn a_plugin_stopped_during_a_tick_draws_no_more() {
    static SLOT: Slot<Painter> = crate::__slot!(Painter);
    let fake = Box::leak(Box::new(FakeHost::default()));
    let api = fake.table_with_hud();
    let mut info = empty_info();
    let calls = Mutex::new(Vec::new());
    let draw = recording_draw(&calls);

    assert_eq!(unsafe { init(&SLOT, &api, &mut info) }, sys::VISE_OK);
    fake.fire_hud(&draw);
    let first_frame = calls.lock().unwrap().len();
    {
        let tick = SLOT.lock();
        tick.as_ref().unwrap().host.stop("a hook panicked");
        fake.fire_hud(&draw);
    }
    fake.fire_hud(&draw);
    unsafe { shutdown(&SLOT, &api) };
    assert_eq!(calls.lock().unwrap().len(), first_frame);
    assert_eq!(fake.logs(), ["Painter: stopped: a hook panicked"]);
}
