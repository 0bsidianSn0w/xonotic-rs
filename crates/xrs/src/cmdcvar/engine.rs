// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.c and engine/cvar.c (declarations) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Engine functions and variables this port uses, and the C library's number parsing.
//!
//! With the difftest feature they link to cmdxrs_* instead: the tests compile cmd.c and cvar.c twice (original and
//! with this port) against stand-ins that log every call, one set per copy.

use super::types::{CmdBuf, CmdInput, CmdState};
use crate::sys::cvar_t;
use core::ffi::{c_char, c_double, c_int, c_long, c_uint, c_void};

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_Con_Printf")]
    pub fn Con_Printf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_Con_Print")]
    pub fn Con_Print(msg: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_Con_DPrintf")]
    pub fn Con_DPrintf(fmt: *const c_char, ...);
    /// always terminates; tells the terminal when it has to cut
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_dpsnprintf")]
    pub fn dpsnprintf(buffer: *mut c_char, size: usize, format: *const c_char, ...) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_FS_Printf")]
    pub fn FS_Printf(file: *mut c_void, format: *const c_char, ...) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_Con_DPrint")]
    pub fn Con_DPrint(msg: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_Cbuf_Lock")]
    pub fn Cbuf_Lock(cbuf: *mut CmdBuf);
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_Cbuf_Unlock")]
    pub fn Cbuf_Unlock(cbuf: *mut CmdBuf);
    /// calls the function that watches this cvar, if there is one
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_Cvar_Callback")]
    pub fn Cvar_Callback(var: *mut cvar_t);
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_prvm_runawaycheck")]
    pub static mut prvm_runawaycheck: bool;
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_developer_extra")]
    pub static developer_extra: cvar_t;
    /// the console's interpreter
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_cmd_local")]
    pub static mut cmd_local: *mut CmdState;
    /// cvars without a description point to this very text
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_cvar_dummy_description")]
    pub static cvar_dummy_description: *const c_char;
    /// what the last COM_ParseToken_* call read
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_com_token")]
    pub static mut com_token: [c_char; crate::msg::token::TOKEN_SIZE];
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_com_token_len")]
    pub static mut com_token_len: c_uint;

    // cvar.c and cmd.c, only there for this port
    /// Z_Malloc: zeroed memory of the zone pool
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cvar_alloc")]
    pub fn xrs_cvar_alloc(size: usize) -> *mut c_void;
    /// the same, at the start of a cache line
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cvar_alloc_node")]
    pub fn xrs_cvar_alloc_node(size: usize) -> *mut c_void;
    /// zeroed memory of the temporary pool
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cvar_alloc_list")]
    pub fn xrs_cvar_alloc_list(size: usize) -> *mut c_void;
    /// Z_Realloc: what is new is zeroed
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cvar_realloc")]
    pub fn xrs_cvar_realloc(data: *mut c_void, size: usize) -> *mut c_void;
    /// Z_Free
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cvar_free")]
    pub fn xrs_cvar_free(data: *mut c_void);
    /// Cvar_IsAutoCvar: the name of the running progs that hold the cvar, or null
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cvar_isautocvar")]
    pub fn xrs_cvar_isautocvar(var: *mut cvar_t) -> *const c_char;
    /// a zeroed cmd_input_t of the command buffer pool
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cbuf_alloc_node")]
    pub fn xrs_cbuf_alloc_node() -> *mut CmdInput;
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cbuf_realloc_text")]
    pub fn xrs_cbuf_realloc_text(text: *mut c_char, size: usize) -> *mut c_char;
    /// the cvar has a new value: tells the players of a server, the server, and running progs, if it is for them
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cvar_changed")]
    pub fn xrs_cvar_changed(var: *mut cvar_t);
    /// the player whose command is running
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cmd_client_name")]
    pub fn xrs_cmd_client_name() -> *const c_char;
    /// whether unknown commands are worth a message
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cmd_tell_unknown")]
    pub fn xrs_cmd_tell_unknown() -> bool;
    /// Mem_Alloc
    #[cfg_attr(feature = "difftest", link_name = "cmdxrs_xrs_cmd_alloc")]
    pub fn xrs_cmd_alloc(pool: *mut c_void, size: usize) -> *mut c_void;
}

/// the C library, in the "C" locale (the engine never sets another)
pub mod libc {
    use super::*;
    unsafe extern "C" {
        pub fn atof(s: *const c_char) -> c_double;
        pub fn atoi(s: *const c_char) -> c_int;
        pub fn strtol(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_long;
        pub fn strcmp(a: *const c_char, b: *const c_char) -> c_int;
    }
}

/// CON_WARN of console.h, in front of a message
macro_rules! warn_text {
    ($s:literal) => {
        concat!("^3", $s, "\0").as_ptr() as *const core::ffi::c_char
    };
}
pub(super) use warn_text;
