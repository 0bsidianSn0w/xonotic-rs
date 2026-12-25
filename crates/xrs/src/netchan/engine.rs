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
use super::channel::{Crypto, NetConn};
use super::slist::Entry;
use super::state::Socket;
use crate::sys::{cvar_s, sizebuf_t};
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

    #[cfg_attr(feature = "difftest", link_name = "netxrs_Con_DPrintf")]
    pub fn Con_DPrintf(fmt: *const c_char, ...);
    /// leaves by longjmp
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Host_Error")]
    pub fn Host_Error(fmt: *const c_char, ...) -> !;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Com_HexDumpToConsole")]
    pub fn Com_HexDumpToConsole(data: *const u8, size: c_int);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_InfoString_SetValue")]
    pub fn InfoString_SetValue(buffer: *mut c_char, size: usize, key: *const c_char, value: *const c_char);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Protocol_Names")]
    pub fn Protocol_Names(buffer: *mut c_char, size: usize);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Cvar_SetValueQuick")]
    pub fn Cvar_SetValueQuick(var: *mut cvar_s, value: f32);

    #[cfg_attr(feature = "difftest", link_name = "netxrs_LHNETADDRESS_FromPort")]
    pub fn LHNETADDRESS_FromPort(address: *mut Address, kind: c_int, port: c_int) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_LHNET_OpenSocket_Connectionless")]
    pub fn LHNET_OpenSocket_Connectionless(address: *mut Address) -> *mut Socket;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_LHNET_CloseSocket")]
    pub fn LHNET_CloseSocket(socket: *mut Socket);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_NetConn_Open")]
    pub fn NetConn_Open(socket: *mut Socket, peer: *const Address) -> *mut NetConn;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_NetConn_UpdateSockets")]
    pub fn NetConn_UpdateSockets();

    #[cfg_attr(feature = "difftest", link_name = "netxrs_Crypto_ClientParsePacket")]
    pub fn Crypto_ClientParsePacket(data: *const u8, len: usize, out: *mut u8, out_len: *mut usize, peer: *mut Address, from: *const c_char) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Crypto_ServerParsePacket")]
    pub fn Crypto_ServerParsePacket(data: *const u8, len: usize, out: *mut u8, out_len: *mut usize, peer: *mut Address) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Crypto_ServerAppendToChallenge")]
    pub fn Crypto_ServerAppendToChallenge(data: *const u8, len: usize, out: *mut u8, out_len: *mut usize, size: usize) -> bool;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Crypto_ServerGetInstance")]
    pub fn Crypto_ServerGetInstance(peer: *mut Address) -> *mut Crypto;
    /// moves the keys of a finished handshake
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Crypto_FinishInstance")]
    pub fn Crypto_FinishInstance(out: *mut Crypto, instance: *mut Crypto) -> bool;

    #[cfg_attr(feature = "difftest", link_name = "netxrs_CL_ParseServerMessage")]
    pub fn CL_ParseServerMessage();
    #[cfg_attr(feature = "difftest", link_name = "netxrs_CL_DisconnectEx")]
    pub fn CL_DisconnectEx(kicked: bool, reason: *const c_char, ...);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_SV_ReadClientMessage")]
    pub fn SV_ReadClientMessage();
    #[cfg_attr(feature = "difftest", link_name = "netxrs_SV_ConnectClient")]
    pub fn SV_ConnectClient(clientnum: c_int, conn: *mut NetConn);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_SV_SendServerinfo")]
    pub fn SV_SendServerinfo(client: *mut u8);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Con_Rcon_Redirect_Init")]
    pub fn Con_Rcon_Redirect_Init(socket: *mut Socket, peer: *mut Address, proquake: bool);
    #[cfg_attr(feature = "difftest", link_name = "netxrs_Con_Rcon_Redirect_End")]
    pub fn Con_Rcon_Redirect_End();

    // lhnet.c, only there for this port
    /// asks the system's resolver; false, and the address unchanged, if it knows no such name
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_lhnet_resolve")]
    pub fn xrs_lhnet_resolve(address: *mut Address, name: *const c_char, port: c_int) -> bool;

    // netconn.c, only there for this port
    /// empties serverlist_cache and gives its memory back
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_slist_clear")]
    pub fn xrs_net_slist_clear();
    /// LHNET_Read and LHNET_Write, the loopback ones under netconn_mutex
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_lhnet_read")]
    pub fn xrs_net_lhnet_read(socket: *mut Socket, data: *mut u8, maxlength: c_int, peer: *mut Address) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_lhnet_write")]
    pub fn xrs_net_lhnet_write(socket: *mut Socket, data: *const u8, length: c_int, peer: *const Address) -> c_int;
    /// Crypto_LoadKeys under the server's lock
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_load_keys")]
    pub fn xrs_net_load_keys();
    /// NetConn_ConnectionEstablished
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_established")]
    pub fn xrs_net_established(socket: *mut Socket, peer: *mut Address, protocol: c_uint);
    /// NetConn_BuildStatusResponse
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_build_status")]
    pub fn xrs_net_build_status(challenge: *const c_char, out: *mut u8, size: usize, full: bool) -> bool;
    /// runs a command; host_client is the same afterwards
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_rcon_command")]
    pub fn xrs_net_rcon_command(command: *const c_char, length: usize);
    /// the public cvar behind this one, or null
    #[cfg_attr(feature = "difftest", link_name = "netxrs_xrs_net_rule_after")]
    pub fn xrs_net_rule_after(name: *const c_char, value: *mut *const c_char) -> *const c_char;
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
