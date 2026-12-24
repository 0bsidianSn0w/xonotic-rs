// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, terencehill, David Knapp (Cloudwalk) and
// bones_was_here (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/keys.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Engine functions and variables this port uses.
//!
//! With the difftest feature they link to keysxrs_* instead: the test compiles keys.c twice (original and with this
//! port), each copy with an engine of its own that logs every call.

use super::{LINE, MAX_BINDMAPS, MAX_KEYS};
use crate::cmdcvar::types::CmdState;
use crate::console::buffer::ConBuffer;
use crate::sys::cvar_t;
use core::ffi::{c_char, c_int, c_long, c_uint, c_void};

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_key_line")]
    pub static mut key_line: [u8; LINE];
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_key_linepos")]
    pub static mut key_linepos: c_int;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_key_insert")]
    pub static mut key_insert: bool;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_key_dest")]
    pub static mut key_dest: c_uint;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_key_consoleactive")]
    pub static mut key_consoleactive: c_int;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_keybindings")]
    pub static mut keybindings: [[*mut c_char; MAX_KEYS]; MAX_BINDMAPS];
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_chat_buffer")]
    pub static mut chat_buffer: [u8; LINE];
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_chat_bufferpos")]
    pub static mut chat_bufferpos: c_int;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_chat_mode")]
    pub static mut chat_mode: i8;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_history")]
    pub static mut history: ConBuffer;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_history_line")]
    pub static mut history_line: c_int;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_history_savedline")]
    pub static mut history_savedline: [u8; LINE];
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_history_searchstring")]
    pub static mut history_searchstring: [u8; LINE];
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_history_matchfound")]
    pub static mut history_matchfound: bool;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_con_backscroll")]
    pub static mut con_backscroll: c_int;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_con_textsize")]
    pub static mut con_textsize: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_vid_conheight")]
    pub static vid_conheight: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_con_closeontoggleconsole")]
    pub static con_closeontoggleconsole: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_developer_insane")]
    pub static developer_insane: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_cl_videoplaying")]
    pub static cl_videoplaying: c_int;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_gamemode")]
    pub static gamemode: c_uint;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_cmd_local")]
    pub static cmd_local: *mut CmdState;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Con_Printf")]
    pub fn Con_Printf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Con_Print")]
    pub fn Con_Print(msg: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Con_DPrintf")]
    pub fn Con_DPrintf(fmt: *const c_char, ...);
    /// always terminates; tells the terminal when it has to cut
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_dpsnprintf")]
    pub fn dpsnprintf(buffer: *mut c_char, size: usize, format: *const c_char, ...) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Cbuf_InsertText")]
    pub fn Cbuf_InsertText(cmd: *mut CmdState, text: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Cbuf_AddText")]
    pub fn Cbuf_AddText(cmd: *mut CmdState, text: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Cmd_ExecuteString")]
    pub fn Cmd_ExecuteString(cmd: *mut CmdState, text: *const c_char, len: usize, src: c_uint, lockmutex: bool);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_CL_ForwardToServer")]
    pub fn CL_ForwardToServer(text: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Con_CompleteCommandLine")]
    pub fn Con_CompleteCommandLine(cmd: *mut CmdState, is_console: bool) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Con_ToggleConsole_f")]
    pub fn Con_ToggleConsole_f(cmd: *mut CmdState);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_ConBuffer_AddLine")]
    pub fn ConBuffer_AddLine(buf: *mut ConBuffer, line: *const c_char, len: c_int, mask: c_uint);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Cvar_SetValueQuick")]
    pub fn Cvar_SetValueQuick(var: *mut cvar_t, value: f32);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Sys_CheckParm")]
    pub fn Sys_CheckParm(parm: *const c_char) -> c_int;
    /// null, or text to be freed
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_Sys_SDL_GetClipboardData")]
    pub fn Sys_SDL_GetClipboardData() -> *mut c_char;
    /// runs QuakeC; true if that used the event
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_CL_VM_InputEvent")]
    pub fn CL_VM_InputEvent(eventtype: c_int, x: f32, y: f32) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_CL_Video_KeyEvent")]
    pub fn CL_Video_KeyEvent(key: c_int, ascii: c_int, down: bool);
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_FS_Read")]
    pub fn FS_Read(file: *mut c_void, buffer: *mut c_void, size: usize) -> i64;
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_FS_Write")]
    pub fn FS_Write(file: *mut c_void, data: *const c_void, size: usize) -> i64;
    /// Z_Malloc
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_xrs_keys_alloc")]
    pub fn xrs_keys_alloc(size: usize) -> *mut c_char;
    /// Z_Free
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_xrs_keys_free")]
    pub fn xrs_keys_free(data: *mut c_char);
    /// MR_KeyEvent, if there is a menu
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_xrs_keys_menu_event")]
    pub fn xrs_keys_menu_event(key: c_int, ascii: c_int, down: bool);
    /// MR_ToggleMenu(1), if there is a menu
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_xrs_keys_menu_toggle")]
    pub fn xrs_keys_menu_toggle();
    /// draws a frame if disconnected: the command may take some time
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_xrs_keys_show_command")]
    pub fn xrs_keys_show_command();
    /// the value of a cvar, "" if there is none
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_xrs_keys_cvar_string")]
    pub fn xrs_keys_cvar_string(name: *const c_char) -> *const c_char;
    /// con_textsize back to its default
    #[cfg_attr(feature = "difftest", link_name = "keysxrs_xrs_keys_reset_textsize")]
    pub fn xrs_keys_reset_textsize();
}
unsafe extern "C" {
    /// the C library's
    pub fn strtol(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_long;
}
