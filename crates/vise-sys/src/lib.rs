//! Raw FFI bindings to the VISE (VI Script Extender) plugin C ABI.
//!
//! These mirror VISE's `sdk/include/vise.h` one-to-one, as of SDK 0.9.0 (C ABI
//! 1.10; v1.1.0's has the same layouts). Nothing is linked: a VISE plugin is a DLL (`.asi`), or on native
//! Linux a `.so`, that exports `vise_plugin_init` / `vise_plugin_shutdown`, and
//! the host hands it a [`vise_host_api_v1`] function table. Use the `vise` crate
//! for a safe API.
//!
//! `VISE_CALL` is `__cdecl` on Windows and nothing on Linux, which is the
//! platform `"C"` ABI on x86_64 for both, so every callback and table slot is
//! `extern "C"`. The game's own functions are not: they have Windows' calling
//! convention on Linux too.
//!
//! C enums are exposed as integer typedefs plus constants rather than Rust
//! enums, because the host may hand back values this crate does not know.

#![no_std]
#![allow(non_camel_case_types, clippy::type_complexity)]

use core::ffi::{c_char, c_void};

mod layout;

pub const VISE_ABI_MAJOR: u16 = 1;
pub const VISE_ABI_MINOR: u16 = 10;

// --- vise_status_t -----------------------------------------------------------

pub type vise_status_t = i32;
pub const VISE_OK: vise_status_t = 0;
pub const VISE_ERR_INVALID_ARG: vise_status_t = 1;
pub const VISE_ERR_ABI_MISMATCH: vise_status_t = 2;
pub const VISE_ERR_NOT_SUPPORTED: vise_status_t = 3;
pub const VISE_ERR_ALREADY_REGISTERED: vise_status_t = 4;
pub const VISE_ERR_OUT_OF_MEMORY: vise_status_t = 5;
pub const VISE_ERR_NOT_FOUND: vise_status_t = 6;
pub const VISE_ERR_UNAVAILABLE: vise_status_t = 7;
pub const VISE_ERR_INTERNAL: vise_status_t = 8;

// --- Basic types -------------------------------------------------------------

/// Borrowed UTF-8 view. Valid only for the duration of the call unless the
/// function's docs say otherwise. `data` may be null when `len` is 0.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_str_view_t {
    pub data: *const c_char,
    pub len: usize,
}

impl vise_str_view_t {
    pub const EMPTY: Self = Self {
        data: core::ptr::null(),
        len: 0,
    };

    /// Borrow a Rust string. The view is only valid while `s` is.
    pub const fn from_str(s: &str) -> Self {
        Self {
            data: s.as_ptr().cast(),
            len: s.len(),
        }
    }

    /// # Safety
    /// `data` must point to `len` readable bytes (or be null with `len == 0`)
    /// that stay valid for `'a`.
    pub unsafe fn as_bytes<'a>(self) -> &'a [u8] {
        if self.data.is_null() || self.len == 0 {
            &[]
        } else {
            // SAFETY: guaranteed by the caller.
            unsafe { core::slice::from_raw_parts(self.data.cast(), self.len) }
        }
    }
}

impl Default for vise_str_view_t {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Opaque generation-counted handle. `id == 0` is never a valid object.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct vise_handle_t {
    pub id: u32,
    pub generation: u32,
}

pub type vise_log_level_t = i32;
pub const VISE_LOG_TRACE: vise_log_level_t = 0;
pub const VISE_LOG_DEBUG: vise_log_level_t = 1;
pub const VISE_LOG_INFO: vise_log_level_t = 2;
pub const VISE_LOG_WARN: vise_log_level_t = 3;
pub const VISE_LOG_ERROR: vise_log_level_t = 4;

/// Host log history (ABI 1.7).
pub const VISE_LOG_HISTORY_LINES: u32 = 512;
pub const VISE_LOG_HISTORY_LINE_BYTES: u32 = 2048;

// --- Callback types ----------------------------------------------------------

/// Receives one stored host log line from `read_log` (ABI 1.7).
pub type vise_log_line_fn = Option<
    unsafe extern "C" fn(
        user: *mut c_void,
        sequence: u64,
        level: vise_log_level_t,
        message: vise_str_view_t,
    ),
>;

/// `dt_seconds` is the time since the previous tick delivered to this callback.
pub type vise_tick_fn = Option<unsafe extern "C" fn(user: *mut c_void, dt_seconds: f64)>;

/// Called on the overlay thread once the shared UI is up.
pub type vise_ui_fn = Option<unsafe extern "C" fn(user: *mut c_void)>;

/// Host event bus limits (ABI 1.3).
pub const VISE_EVENT_MAX_NAME_BYTES: u32 = 128;
pub const VISE_EVENT_MAX_PAYLOAD_BYTES: u32 = 32768;

pub const VISE_EVENT_EMIT_NONE: u32 = 0;
/// Always enqueue for delivery on the script tick thread.
pub const VISE_EVENT_EMIT_DEFERRED: u32 = 1 << 0;
/// Skip subscriptions owned by the calling plugin.
pub const VISE_EVENT_EMIT_EXCLUDE_SELF: u32 = 1 << 1;

/// Invoked on the script tick thread when a matching host event is delivered.
pub type vise_event_fn = Option<
    unsafe extern "C" fn(user: *mut c_void, name: vise_str_view_t, payload_json: vise_str_view_t),
>;

/// Entry point for a cooperative native script fiber (ABI 1.4).
pub type vise_script_fn = Option<unsafe extern "C" fn(user: *mut c_void)>;

pub const VISE_TEXT_ALIGN_LEFT: i32 = 0;
pub const VISE_TEXT_ALIGN_CENTER: i32 = 1;
pub const VISE_TEXT_ALIGN_RIGHT: i32 = 2;

pub const VISE_TEXT_WEIGHT_REGULAR: i32 = 0;
pub const VISE_TEXT_WEIGHT_SEMIBOLD: i32 = 1;
pub const VISE_TEXT_WEIGHT_BOLD: i32 = 2;

pub const VISE_GRADIENT_HORIZONTAL: i32 = 0;
pub const VISE_GRADIENT_VERTICAL: i32 = 1;

// --- Overlay draw API (ABI 1.4+) --------------------------------------------

/// 2D immediate-mode overlay drawing primitives passed to [`vise_hud_fn`].
/// Pixels, origin top-left; RGBA in 0.0..=1.0. Borrowed for the callback only.
///
/// Slots after `measure_text` were appended later: check `size` before use.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_draw_api_v1 {
    pub size: u32,
    pub ctx: *mut c_void,
    pub viewport_width: f32,
    pub viewport_height: f32,

    pub draw_rect: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            r: f32,
            g: f32,
            b: f32,
            a: f32,
            rounding: f32,
        ),
    >,
    pub draw_rect_outline: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            r: f32,
            g: f32,
            b: f32,
            a: f32,
            rounding: f32,
            thickness: f32,
        ),
    >,
    pub draw_line: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            x1: f32,
            y1: f32,
            x2: f32,
            y2: f32,
            r: f32,
            g: f32,
            b: f32,
            a: f32,
            thickness: f32,
        ),
    >,
    pub draw_text: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            x: f32,
            y: f32,
            text: vise_str_view_t,
            font_scale: f32,
            r: f32,
            g: f32,
            b: f32,
            a: f32,
            align: i32,
        ),
    >,
    pub measure_text: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            text: vise_str_view_t,
            font_scale: f32,
            out_width: *mut f32,
            out_height: *mut f32,
        ),
    >,

    // ABI 1.8
    pub draw_text_px: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            x: f32,
            y: f32,
            text: vise_str_view_t,
            size_px: f32,
            weight: i32,
            r: f32,
            g: f32,
            b: f32,
            a: f32,
            align: i32,
        ),
    >,
    pub measure_text_px: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            text: vise_str_view_t,
            size_px: f32,
            weight: i32,
            out_width: *mut f32,
            out_height: *mut f32,
        ),
    >,

    // ABI 1.10
    pub draw_rect_gradient: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            r0: f32,
            g0: f32,
            b0: f32,
            a0: f32,
            r1: f32,
            g1: f32,
            b1: f32,
            a1: f32,
            direction: i32,
        ),
    >,
    pub push_clip_rect:
        Option<unsafe extern "C" fn(ctx: *mut c_void, x: f32, y: f32, w: f32, h: f32)>,
    pub pop_clip_rect: Option<unsafe extern "C" fn(ctx: *mut c_void)>,
    pub create_canvas:
        Option<unsafe extern "C" fn(ctx: *mut c_void, width: u32, height: u32) -> u32>,
    pub update_canvas: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            canvas_id: u32,
            rgba: *const u8,
            byte_len: usize,
            stride_bytes: u32,
        ) -> i32,
    >,
    pub draw_canvas: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            canvas_id: u32,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            r: f32,
            g: f32,
            b: f32,
            a: f32,
        ) -> i32,
    >,
    pub destroy_canvas: Option<unsafe extern "C" fn(ctx: *mut c_void, canvas_id: u32)>,
}

/// Per-frame 2D HUD draw callback on the overlay render thread (ABI 1.4).
/// Do NOT invoke game natives from this callback.
pub type vise_hud_fn =
    Option<unsafe extern "C" fn(user: *mut c_void, draw: *const vise_draw_api_v1)>;

pub const VISE_KEY_MOD_NONE: u32 = 0;
pub const VISE_KEY_MOD_SHIFT: u32 = 1 << 0;
pub const VISE_KEY_MOD_CTRL: u32 = 1 << 1;
pub const VISE_KEY_MOD_ALT: u32 = 1 << 2;
pub const VISE_KEY_MOD_REPEAT: u32 = 1 << 3;

/// Key press (`down == 1`) or release (`down == 0`) in the game window
/// (ABI 1.4). May run on the game window thread: do NOT invoke natives.
pub type vise_key_fn =
    Option<unsafe extern "C" fn(user: *mut c_void, vk_code: u32, down: i32, modifiers: u32)>;

// --- Pause menu (ABI 1.5+) ---------------------------------------------------

pub const VISE_PAUSE_ENTRY_MAX_LABEL_BYTES: u32 = 255;

pub type vise_pause_command_kind_t = i32;
pub const VISE_PAUSE_CMD_UNKNOWN: vise_pause_command_kind_t = 0;
pub const VISE_PAUSE_CMD_ACCEPT: vise_pause_command_kind_t = 1;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_pause_command_v1 {
    pub size: u32,
    /// A [`vise_pause_command_kind_t`].
    pub kind: u32,
    /// Event vtable RVA relative to the game image base, or 0.
    pub event_rva: u64,
    /// Borrowed game UI router pointer.
    pub router: *mut c_void,
    /// Borrowed game UI event pointer.
    pub event: *mut c_void,
}

/// Return non-zero if the plugin handled the selection.
pub type vise_pause_select_fn =
    Option<unsafe extern "C" fn(user: *mut c_void, entry: vise_handle_t) -> i32>;

/// Return non-zero to consume the command.
pub type vise_pause_command_fn = Option<
    unsafe extern "C" fn(
        user: *mut c_void,
        entry: vise_handle_t,
        command: *const vise_pause_command_v1,
    ) -> i32,
>;

pub const VISE_PAUSE_ENTRY_DESC_V15_SIZE: u32 = 48;
pub const VISE_PAUSE_ENTRY_DESC_ICON_SIZE: u32 = 64;

pub type vise_pause_icon_kind_t = i32;
/// Clone Settings (stock child 5).
pub const VISE_PAUSE_ICON_DEFAULT: vise_pause_icon_kind_t = 0;
/// NOT_SUPPORTED by current hosts.
pub const VISE_PAUSE_ICON_NONE: vise_pause_icon_kind_t = 1;
/// Clone stock child `icon_index` (0..=5).
pub const VISE_PAUSE_ICON_STOCK: vise_pause_icon_kind_t = 2;
/// NOT_SUPPORTED by current hosts.
pub const VISE_PAUSE_ICON_KEY: vise_pause_icon_kind_t = 3;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_pause_entry_desc_v1 {
    pub size: u32,
    /// Reserved; must be 0.
    pub flags: u32,
    /// 1..=255 UTF-8 bytes, no control characters.
    pub label: vise_str_view_t,
    pub on_select: vise_pause_select_fn,
    pub on_command: vise_pause_command_fn,
    pub user: *mut c_void,
    // ABI 1.9: present when size >= VISE_PAUSE_ENTRY_DESC_ICON_SIZE.
    pub icon_kind: u32,
    pub icon_index: u32,
    pub icon_key: u64,
}

// --- Hooks (ABI 1.6) ---------------------------------------------------------

pub const VISE_HOOK_MAX_EXPECTED_BYTES: u32 = 32;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_hook_desc_v1 {
    /// Must be `size_of::<vise_hook_desc_v1>()`.
    pub size: u32,
    /// Reserved; must be 0.
    pub flags: u32,
    /// Function entry, relative to the game image base.
    pub target_rva: u64,
    /// Required: called instead of the function.
    pub detour: *mut c_void,
    /// Optional: receives a pointer that calls the original.
    pub original: *mut *mut c_void,
    /// Optional: bytes the function must start with.
    pub expected: *const u8,
    /// 0, or 1..=VISE_HOOK_MAX_EXPECTED_BYTES.
    pub expected_len: u32,
    /// Must be 0.
    pub reserved: u32,
}

// --- Natives (ABI 1.1) -------------------------------------------------------

pub const VISE_NATIVE_MAX_ARGS: usize = 32;
pub const VISE_NATIVE_MAX_RETURNS: usize = 4;

/// Fixed-capacity call context. Each slot is one 8-byte RAGE script stack
/// cell; 16-byte entity handles and 3D vectors span 2 consecutive slots.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_native_ctx_v1 {
    /// Must be `size_of::<vise_native_ctx_v1>()`.
    pub size: u32,
    pub arg_count: u32,
    pub return_count: u32,
    /// Reserved; must be 0.
    pub flags: u32,
    pub args: [u64; VISE_NATIVE_MAX_ARGS],
    pub returns: [u64; VISE_NATIVE_MAX_RETURNS],
}

impl Default for vise_native_ctx_v1 {
    fn default() -> Self {
        Self {
            size: core::mem::size_of::<Self>() as u32,
            arg_count: 0,
            return_count: 0,
            flags: 0,
            args: [0; VISE_NATIVE_MAX_ARGS],
            returns: [0; VISE_NATIVE_MAX_RETURNS],
        }
    }
}

/// Matched target game image identity (ABI 1.2).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_target_image_info_v1 {
    pub size: u32,
    pub coff_timestamp: u32,
    pub base_address: u64,
    pub image_size: u64,
    /// Borrowed view valid for the life of the host session.
    pub build: vise_str_view_t,
}

// --- Host table --------------------------------------------------------------

/// Size-tagged host vtable. Check `size`, `abi_major` and `abi_minor` before
/// calling anything; pass `ctx` back as the first argument of every slot.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_host_api_v1 {
    pub size: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    pub ctx: *mut c_void,

    pub log: Option<
        unsafe extern "C" fn(ctx: *mut c_void, level: vise_log_level_t, message: vise_str_view_t),
    >,
    pub register_tick: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            fn_: vise_tick_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_tick:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,
    pub query_capability: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            name: vise_str_view_t,
            out_present: *mut i32,
        ) -> vise_status_t,
    >,
    pub register_ui: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            tab_name: vise_str_view_t,
            fn_: vise_ui_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_ui:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,

    // --- ABI 1.1 ---
    pub invoke_native: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            native_hash: u64,
            call_ctx: *mut vise_native_ctx_v1,
        ) -> vise_status_t,
    >,
    pub invoke_interface: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            type_id: u32,
            method_slot: u32,
            call_ctx: *mut vise_native_ctx_v1,
        ) -> vise_status_t,
    >,
    pub resolve_native_name: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            name: vise_str_view_t,
            out_hash: *mut u64,
        ) -> vise_status_t,
    >,

    // --- ABI 1.2 ---
    pub is_menu_open:
        Option<unsafe extern "C" fn(ctx: *mut c_void, out_open: *mut i32) -> vise_status_t>,
    pub target_image: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            out_info: *mut vise_target_image_info_v1,
        ) -> vise_status_t,
    >,

    // --- ABI 1.3 ---
    pub subscribe_event: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            name: vise_str_view_t,
            fn_: vise_event_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unsubscribe_event:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,
    pub emit_event: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            name: vise_str_view_t,
            payload_json: vise_str_view_t,
            flags: u32,
        ) -> vise_status_t,
    >,

    // --- ABI 1.4 ---
    pub register_script: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            fn_: vise_script_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_script:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,
    pub script_wait: Option<unsafe extern "C" fn(ctx: *mut c_void, ms: f64) -> vise_status_t>,
    pub register_hud: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            fn_: vise_hud_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_hud:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,
    pub register_key: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            fn_: vise_key_fn,
            user: *mut c_void,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_key:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,

    // --- ABI 1.5 ---
    pub register_pause_entry: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            desc: *const vise_pause_entry_desc_v1,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_pause_entry:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,
    pub set_pause_page_active: Option<
        unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t, active: i32) -> vise_status_t,
    >,
    pub return_to_pause_entry:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,

    // --- ABI 1.6 ---
    pub register_hook: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            desc: *const vise_hook_desc_v1,
            out_handle: *mut vise_handle_t,
        ) -> vise_status_t,
    >,
    pub unregister_hook:
        Option<unsafe extern "C" fn(ctx: *mut c_void, handle: vise_handle_t) -> vise_status_t>,

    // --- ABI 1.7 ---
    pub read_log: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            after_sequence: u64,
            fn_: vise_log_line_fn,
            user: *mut c_void,
            out_last_sequence: *mut u64,
        ) -> vise_status_t,
    >,
}

// --- Anim pose service (exported by the Luau plugin, not a host slot) -------

pub const VISE_SERVICE_ANIM_POSE_V1: &core::ffi::CStr = c"vise.anim_pose.v1";

pub const VISE_ANIM_POSE_WRITE_ROTATION: u32 = 1 << 0;
pub const VISE_ANIM_POSE_WRITE_TRANSLATION: u32 = 1 << 1;
pub const VISE_ANIM_POSE_ADDITIVE: u32 = 1 << 2;
pub const VISE_ANIM_POSE_WRITE_SCALE: u32 = 1 << 3;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_anim_pose_override_v1 {
    pub size: u32,
    /// JOAAT32 of the lowercased bone name.
    pub bone: u32,
    pub flags: u32,
    pub weight: f32,
    pub rot_x: f32,
    pub rot_y: f32,
    pub rot_z: f32,
    pub rot_w: f32,
    pub pos_x: f32,
    pub pos_y: f32,
    pub pos_z: f32,
    pub ttl_ms: i64,
    pub scale_x: f32,
    pub scale_y: f32,
    pub scale_z: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_anim_pose_api_v1 {
    pub size: u32,
    pub reserved: u32,
    pub ctx: *mut c_void,
    pub set_override: Option<
        unsafe extern "C" fn(
            ctx: *mut c_void,
            ped: u64,
            owner_tag: u64,
            override_: *const vise_anim_pose_override_v1,
        ) -> vise_status_t,
    >,
    pub clear_ped: Option<unsafe extern "C" fn(ctx: *mut c_void, ped: u64) -> vise_status_t>,
    pub clear_owner:
        Option<unsafe extern "C" fn(ctx: *mut c_void, owner_tag: u64) -> vise_status_t>,
    pub is_hook_active: Option<unsafe extern "C" fn(ctx: *mut c_void) -> i32>,
}

// --- Plugin entry points -----------------------------------------------------

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct vise_plugin_info_v1 {
    pub size: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    /// Must stay valid for the life of the plugin.
    pub name: vise_str_view_t,
    pub version: vise_str_view_t,
    pub author: vise_str_view_t,
}

/// Signature of the `vise_plugin_init` export every `.asi` provides.
pub type vise_plugin_entry_fn = unsafe extern "C" fn(
    host: *const vise_host_api_v1,
    info: *mut vise_plugin_info_v1,
) -> vise_status_t;

/// Signature of the optional `vise_plugin_shutdown` export.
pub type vise_plugin_shutdown_fn = unsafe extern "C" fn(host: *const vise_host_api_v1);

// --- Ports of the header's static inline helpers ----------------------------

#[inline]
pub const fn vise_handle_valid(handle: vise_handle_t) -> bool {
    handle.id != 0
}

/// Port of `vise_host_compatible`: major must match, host minor must be at
/// least [`VISE_ABI_MINOR`], and `size` must cover this crate's table.
///
/// # Safety
/// `host` must be null or point to a readable `vise_host_api_v1` prefix of at
/// least its `size` field.
#[inline]
pub unsafe fn vise_host_compatible(host: *const vise_host_api_v1) -> bool {
    if host.is_null() {
        return false;
    }
    // SAFETY: non-null and readable per the caller; the header fields are
    // read individually so a short table is never read past `size`.
    let (size, major, minor) = unsafe { ((*host).size, (*host).abi_major, (*host).abi_minor) };
    size as usize >= core::mem::size_of::<vise_host_api_v1>()
        && major == VISE_ABI_MAJOR
        && minor >= VISE_ABI_MINOR
}

pub const fn vise_status_name(status: vise_status_t) -> &'static str {
    match status {
        VISE_OK => "ok",
        VISE_ERR_INVALID_ARG => "invalid_arg",
        VISE_ERR_ABI_MISMATCH => "abi_mismatch",
        VISE_ERR_NOT_SUPPORTED => "not_supported",
        VISE_ERR_ALREADY_REGISTERED => "already_registered",
        VISE_ERR_OUT_OF_MEMORY => "out_of_memory",
        VISE_ERR_NOT_FOUND => "not_found",
        VISE_ERR_UNAVAILABLE => "unavailable",
        VISE_ERR_INTERNAL => "internal",
        _ => "unknown",
    }
}
