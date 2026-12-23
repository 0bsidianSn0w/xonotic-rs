// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/netconn.c (declarations) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Engine functions this port calls. None of them keeps a pointer it is given.
//!
//! With the difftest feature they link to netxrs_* instead: the tests compile netconn.c twice (original and with this
//! port) against stand-ins that log every call, one set per copy.

use super::address::Address;
use super::channel::Crypto;
use super::slist::Entry;
use crate::sys::sizebuf_t;
use core::ffi::{c_char, c_int, c_long, c_uint, c_void};

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Con_Printf")]
    pub fn Con_Printf(fmt: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Con_Print")]
    pub fn Con_Print(msg: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Con_DPrint")]
    pub fn Con_DPrint(msg: *const c_char);
    /// to the terminal only
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Sys_Print")]
    pub fn Sys_Print(text: *const c_char, len: usize);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Sys_DirtyTime")]
    pub fn Sys_DirtyTime() -> f64;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_rand")]
    pub fn rand() -> c_int;

    #[cfg_attr(feature = "difftest", link_name = "netxrs_SZ_Clear")]
    pub fn SZ_Clear(buf: *mut sizebuf_t);
    /// may leave by longjmp (Host_Error) when the buffer is too small
    #[cfg_attr(feature = "difftest", link_name = "netxrs_SZ_Write")]
    pub fn SZ_Write(buf: *mut sizebuf_t, data: *const u8, length: c_int);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_SZ_HexDumpToConsole")]
    pub fn SZ_HexDumpToConsole(buf: *const sizebuf_t);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_MSG_BeginReading")]
    pub fn MSG_BeginReading(buf: *mut sizebuf_t);

    #[cfg_attr(feature = "difftest", link_name = "netxrs_NetConn_Write")]
    pub fn NetConn_Write(socket: *mut c_void, data: *const c_void, length: c_int, peer: *const Address) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Crypto_EncryptPacket")]
    pub fn Crypto_EncryptPacket(crypto: *mut Crypto, src: *const c_void, src_len: usize, dst: *mut c_void, dst_len: *mut usize, dst_size: usize) -> *const c_void;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Crypto_DecryptPacket")]
    pub fn Crypto_DecryptPacket(crypto: *mut Crypto, src: *const c_void, src_len: usize, dst: *mut c_void, dst_len: *mut usize, dst_size: usize) -> *const c_void;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Crypto_RetrieveHostKey")]
    pub fn Crypto_RetrieveHostKey(peer: *mut Address, keyid: *mut c_int, keyfp: *mut c_char, keyfp_size: usize, idfp: *mut c_char, idfp_size: usize, aeslevel: *mut c_int, issigned: *mut bool) -> bool;

    #[cfg_attr(feature = "difftest", link_name = "netxrs_LHNETADDRESS_FromString")]
    pub fn LHNETADDRESS_FromString(address: *mut Address, string: *const c_char, defaultport: c_int) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_matchpattern_with_separator")]
    pub fn matchpattern_with_separator(text: *const c_char, pattern: *const c_char, caseinsensitive: c_int, separators: *const c_char, wildcard_least_one: bool) -> c_int;

    // netconn.c, only there for this port
    /// 64 more entries in serverlist_cache
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_slist_grow")]
    pub fn xrs_net_slist_grow();
    /// MR_GetServerListEntryCategory: the menu's QuakeC may decide
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_slist_category")]
    pub fn xrs_net_slist_category(entry: *const Entry) -> c_int;
    /// the clock check of a timed rcon password, `s` starts with the sender's time
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_rcon_time_ok")]
    pub fn xrs_net_rcon_time_ok(s: *const c_char) -> bool;
}

/// for the casts of printf arguments
pub type Long = c_long;
pub type Uint = c_uint;
