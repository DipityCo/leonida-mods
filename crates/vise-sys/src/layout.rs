//! Compile-time layout checks against VISE's `sdk/include/vise.h`.
//!
//! Generated from a clang `sizeof`/`offsetof` dump of the header;
//! the same numbers were verified for x86_64-pc-windows-msvc and -gnu.
//! Regenerate when the header is updated.

#![cfg(target_pointer_width = "64")]

use crate::*;
use core::mem::{align_of, offset_of, size_of};

const _: () = assert!(size_of::<vise_str_view_t>() == 16);
const _: () = assert!(align_of::<vise_str_view_t>() == 8);
const _: () = assert!(offset_of!(vise_str_view_t, data) == 0);
const _: () = assert!(offset_of!(vise_str_view_t, len) == 8);

const _: () = assert!(size_of::<vise_handle_t>() == 8);
const _: () = assert!(align_of::<vise_handle_t>() == 4);
const _: () = assert!(offset_of!(vise_handle_t, id) == 0);
const _: () = assert!(offset_of!(vise_handle_t, generation) == 4);

const _: () = assert!(size_of::<vise_draw_api_v1>() == 136);
const _: () = assert!(align_of::<vise_draw_api_v1>() == 8);
const _: () = assert!(offset_of!(vise_draw_api_v1, size) == 0);
const _: () = assert!(offset_of!(vise_draw_api_v1, ctx) == 8);
const _: () = assert!(offset_of!(vise_draw_api_v1, viewport_width) == 16);
const _: () = assert!(offset_of!(vise_draw_api_v1, viewport_height) == 20);
const _: () = assert!(offset_of!(vise_draw_api_v1, draw_rect) == 24);
const _: () = assert!(offset_of!(vise_draw_api_v1, draw_rect_outline) == 32);
const _: () = assert!(offset_of!(vise_draw_api_v1, draw_line) == 40);
const _: () = assert!(offset_of!(vise_draw_api_v1, draw_text) == 48);
const _: () = assert!(offset_of!(vise_draw_api_v1, measure_text) == 56);
const _: () = assert!(offset_of!(vise_draw_api_v1, draw_text_px) == 64);
const _: () = assert!(offset_of!(vise_draw_api_v1, measure_text_px) == 72);
const _: () = assert!(offset_of!(vise_draw_api_v1, draw_rect_gradient) == 80);
const _: () = assert!(offset_of!(vise_draw_api_v1, push_clip_rect) == 88);
const _: () = assert!(offset_of!(vise_draw_api_v1, pop_clip_rect) == 96);
const _: () = assert!(offset_of!(vise_draw_api_v1, create_canvas) == 104);
const _: () = assert!(offset_of!(vise_draw_api_v1, update_canvas) == 112);
const _: () = assert!(offset_of!(vise_draw_api_v1, draw_canvas) == 120);
const _: () = assert!(offset_of!(vise_draw_api_v1, destroy_canvas) == 128);

const _: () = assert!(size_of::<vise_pause_command_v1>() == 32);
const _: () = assert!(align_of::<vise_pause_command_v1>() == 8);
const _: () = assert!(offset_of!(vise_pause_command_v1, size) == 0);
const _: () = assert!(offset_of!(vise_pause_command_v1, kind) == 4);
const _: () = assert!(offset_of!(vise_pause_command_v1, event_rva) == 8);
const _: () = assert!(offset_of!(vise_pause_command_v1, router) == 16);
const _: () = assert!(offset_of!(vise_pause_command_v1, event) == 24);

const _: () = assert!(size_of::<vise_pause_entry_desc_v1>() == 64);
const _: () = assert!(align_of::<vise_pause_entry_desc_v1>() == 8);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, size) == 0);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, flags) == 4);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, label) == 8);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, on_select) == 24);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, on_command) == 32);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, user) == 40);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, icon_kind) == 48);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, icon_index) == 52);
const _: () = assert!(offset_of!(vise_pause_entry_desc_v1, icon_key) == 56);

const _: () = assert!(size_of::<vise_hook_desc_v1>() == 48);
const _: () = assert!(align_of::<vise_hook_desc_v1>() == 8);
const _: () = assert!(offset_of!(vise_hook_desc_v1, size) == 0);
const _: () = assert!(offset_of!(vise_hook_desc_v1, flags) == 4);
const _: () = assert!(offset_of!(vise_hook_desc_v1, target_rva) == 8);
const _: () = assert!(offset_of!(vise_hook_desc_v1, detour) == 16);
const _: () = assert!(offset_of!(vise_hook_desc_v1, original) == 24);
const _: () = assert!(offset_of!(vise_hook_desc_v1, expected) == 32);
const _: () = assert!(offset_of!(vise_hook_desc_v1, expected_len) == 40);
const _: () = assert!(offset_of!(vise_hook_desc_v1, reserved) == 44);

const _: () = assert!(size_of::<vise_native_ctx_v1>() == 304);
const _: () = assert!(align_of::<vise_native_ctx_v1>() == 8);
const _: () = assert!(offset_of!(vise_native_ctx_v1, size) == 0);
const _: () = assert!(offset_of!(vise_native_ctx_v1, arg_count) == 4);
const _: () = assert!(offset_of!(vise_native_ctx_v1, return_count) == 8);
const _: () = assert!(offset_of!(vise_native_ctx_v1, flags) == 12);
const _: () = assert!(offset_of!(vise_native_ctx_v1, args) == 16);
const _: () = assert!(offset_of!(vise_native_ctx_v1, returns) == 272);

const _: () = assert!(size_of::<vise_target_image_info_v1>() == 40);
const _: () = assert!(align_of::<vise_target_image_info_v1>() == 8);
const _: () = assert!(offset_of!(vise_target_image_info_v1, size) == 0);
const _: () = assert!(offset_of!(vise_target_image_info_v1, coff_timestamp) == 4);
const _: () = assert!(offset_of!(vise_target_image_info_v1, base_address) == 8);
const _: () = assert!(offset_of!(vise_target_image_info_v1, image_size) == 16);
const _: () = assert!(offset_of!(vise_target_image_info_v1, build) == 24);

const _: () = assert!(size_of::<vise_host_api_v1>() == 240);
const _: () = assert!(align_of::<vise_host_api_v1>() == 8);
const _: () = assert!(offset_of!(vise_host_api_v1, size) == 0);
const _: () = assert!(offset_of!(vise_host_api_v1, abi_major) == 4);
const _: () = assert!(offset_of!(vise_host_api_v1, abi_minor) == 6);
const _: () = assert!(offset_of!(vise_host_api_v1, ctx) == 8);
const _: () = assert!(offset_of!(vise_host_api_v1, log) == 16);
const _: () = assert!(offset_of!(vise_host_api_v1, register_tick) == 24);
const _: () = assert!(offset_of!(vise_host_api_v1, unregister_tick) == 32);
const _: () = assert!(offset_of!(vise_host_api_v1, query_capability) == 40);
const _: () = assert!(offset_of!(vise_host_api_v1, register_ui) == 48);
const _: () = assert!(offset_of!(vise_host_api_v1, unregister_ui) == 56);
const _: () = assert!(offset_of!(vise_host_api_v1, invoke_native) == 64);
const _: () = assert!(offset_of!(vise_host_api_v1, invoke_interface) == 72);
const _: () = assert!(offset_of!(vise_host_api_v1, resolve_native_name) == 80);
const _: () = assert!(offset_of!(vise_host_api_v1, is_menu_open) == 88);
const _: () = assert!(offset_of!(vise_host_api_v1, target_image) == 96);
const _: () = assert!(offset_of!(vise_host_api_v1, subscribe_event) == 104);
const _: () = assert!(offset_of!(vise_host_api_v1, unsubscribe_event) == 112);
const _: () = assert!(offset_of!(vise_host_api_v1, emit_event) == 120);
const _: () = assert!(offset_of!(vise_host_api_v1, register_script) == 128);
const _: () = assert!(offset_of!(vise_host_api_v1, unregister_script) == 136);
const _: () = assert!(offset_of!(vise_host_api_v1, script_wait) == 144);
const _: () = assert!(offset_of!(vise_host_api_v1, register_hud) == 152);
const _: () = assert!(offset_of!(vise_host_api_v1, unregister_hud) == 160);
const _: () = assert!(offset_of!(vise_host_api_v1, register_key) == 168);
const _: () = assert!(offset_of!(vise_host_api_v1, unregister_key) == 176);
const _: () = assert!(offset_of!(vise_host_api_v1, register_pause_entry) == 184);
const _: () = assert!(offset_of!(vise_host_api_v1, unregister_pause_entry) == 192);
const _: () = assert!(offset_of!(vise_host_api_v1, set_pause_page_active) == 200);
const _: () = assert!(offset_of!(vise_host_api_v1, return_to_pause_entry) == 208);
const _: () = assert!(offset_of!(vise_host_api_v1, register_hook) == 216);
const _: () = assert!(offset_of!(vise_host_api_v1, unregister_hook) == 224);
const _: () = assert!(offset_of!(vise_host_api_v1, read_log) == 232);

const _: () = assert!(size_of::<vise_anim_pose_override_v1>() == 72);
const _: () = assert!(align_of::<vise_anim_pose_override_v1>() == 8);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, size) == 0);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, bone) == 4);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, flags) == 8);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, weight) == 12);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, rot_x) == 16);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, rot_y) == 20);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, rot_z) == 24);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, rot_w) == 28);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, pos_x) == 32);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, pos_y) == 36);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, pos_z) == 40);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, ttl_ms) == 48);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, scale_x) == 56);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, scale_y) == 60);
const _: () = assert!(offset_of!(vise_anim_pose_override_v1, scale_z) == 64);

const _: () = assert!(size_of::<vise_anim_pose_api_v1>() == 48);
const _: () = assert!(align_of::<vise_anim_pose_api_v1>() == 8);
const _: () = assert!(offset_of!(vise_anim_pose_api_v1, size) == 0);
const _: () = assert!(offset_of!(vise_anim_pose_api_v1, reserved) == 4);
const _: () = assert!(offset_of!(vise_anim_pose_api_v1, ctx) == 8);
const _: () = assert!(offset_of!(vise_anim_pose_api_v1, set_override) == 16);
const _: () = assert!(offset_of!(vise_anim_pose_api_v1, clear_ped) == 24);
const _: () = assert!(offset_of!(vise_anim_pose_api_v1, clear_owner) == 32);
const _: () = assert!(offset_of!(vise_anim_pose_api_v1, is_hook_active) == 40);

const _: () = assert!(size_of::<vise_plugin_info_v1>() == 56);
const _: () = assert!(align_of::<vise_plugin_info_v1>() == 8);
const _: () = assert!(offset_of!(vise_plugin_info_v1, size) == 0);
const _: () = assert!(offset_of!(vise_plugin_info_v1, abi_major) == 4);
const _: () = assert!(offset_of!(vise_plugin_info_v1, abi_minor) == 6);
const _: () = assert!(offset_of!(vise_plugin_info_v1, name) == 8);
const _: () = assert!(offset_of!(vise_plugin_info_v1, version) == 24);
const _: () = assert!(offset_of!(vise_plugin_info_v1, author) == 40);
