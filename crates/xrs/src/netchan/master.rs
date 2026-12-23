// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/netconn.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The lists of servers that master servers send.

use super::engine::*;
use super::slist::{List, PROTOCOL_DARKPLACES7};
use super::text::Print;
use core::ffi::{c_char, c_int};

// dpmasterstatus: 0 not asked, 1 asked
const RESPONSE: u8 = 2;
/// the list's end was received
const COMPLETE: u8 = 3;

// serverlist_querystage
const STAGE_QWMASTERS: u8 = 2;
const STAGE_SERVERS: u8 = 4;

/// "1.2.3.4:port"
fn ip4(out: &mut [u8], ip: &[u8], port: u16) -> usize {
    let mut p = Print::new(out);
    for (i, &b) in ip.iter().enumerate() {
        p.int(b as i64, 0).put(if i == 3 { b":" } else { b"." });
    }
    p.int(port as i64, 0).finish() as usize
}

/// "[1:2:3:4:5:6:7:8]:port"
fn ip6(out: &mut [u8], ip: &[u8], port: u16) -> usize {
    let mut p = Print::new(out);
    for (i, b) in ip.chunks_exact(2).enumerate() {
        p.put(if i == 0 { b"[" } else { b":" }).hex(u16::from_be_bytes([b[0], b[1]]) as u64);
    }
    p.put(b"]:").int(port as i64, 0).finish() as usize
}

fn port(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

/// NetConn_ClientParsePacket_ServerList_ParseDPList from where the master is known. `data` is a row of \ and 6 bytes
/// (IPv4) and, if `isextended`, / and 18 bytes (IPv6); "\EOT\0\0\0" ends the last packet.
///
/// `status` are the `masters` states of the masters, `masternum` is the one that sent this. If that is none of them
/// (net_sourceaddresscheck 0) only its servers count; the C then used the memory behind the arrays.
///
/// # Safety
/// `list` points to the engine's globals, `data` has `length` bytes, `status` has `masters`, `name` is
/// NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_dp_masterlist(list: &List, data: *const u8, length: c_int, isextended: bool, status: *mut u8, masters: usize, masternum: usize, name: *const c_char) {
    let mut data = core::slice::from_raw_parts(data, length.max(0) as usize);
    let status = core::slice::from_raw_parts_mut(status, masters);
    let extended = if isextended { c"(extended) " } else { c"" }.as_ptr();

    list.count_master_reply();
    let mut complete = false;
    if let Some(s) = status.get_mut(masternum) {
        *s = (*s).max(RESPONSE); // the packets may arrive in any order
        complete = *s == COMPLETE;
    }
    if complete {
        Con_Printf(c"^3Received out of order DarkPlaces server list %sfrom %s\n".as_ptr(), extended, name);
    } else if list.consoleoutput() || list.debug() {
        Con_Printf(c"^5Received DarkPlaces server list %sfrom %s\n".as_ptr(), extended, name);
    }

    // An address without a port (or the broadcast address) leaves the text of the last one, which is then known
    // already. Before any other it is skipped; the C used what was in memory.
    let mut text = [0u8; 128];
    let mut len = 0;
    while data.len() >= 7 {
        if data[0] == b'\\' {
            let port = port(&data[5..7]);
            if port != 0 && data[1..5] != [0xff; 4] {
                len = ip4(&mut text, &data[1..5], port);
            } else if port == 0 && data[1..5] == *b"EOT\0" {
                if let Some(s) = status.get_mut(masternum) {
                    *s = COMPLETE;
                }
                if list.debug() {
                    Con_Printf(c"^4End Of Transmission %sfrom %s\n".as_ptr(), extended, name);
                }
                break;
            }
            data = &data[7..];
        } else if data[0] == b'/' && isextended && data.len() >= 19 {
            let port = port(&data[17..19]);
            if port != 0 {
                len = ip6(&mut text, &data[1..17], port);
            }
            data = &data[19..];
        } else {
            Con_Print(c"^3Error while parsing the server list\n".as_ptr());
            break;
        }
        if len == 0 {
            if list.full() {
                break;
            }
            continue;
        }
        if list.verbose() {
            Con_Printf(c"Requesting info from DarkPlaces server %s\n".as_ptr(), text.as_ptr());
        }
        if !list.prepare_query(PROTOCOL_DARKPLACES7, &text[..len], false) {
            break;
        }
    }

    // QuakeWorld's masters don't tell when they are done, so with them the timeout decides
    if *list.querystage() & STAGE_QWMASTERS == 0 && status.iter().all(|&s| s == 0 || s >= COMPLETE) {
        *list.querystage() = STAGE_SERVERS;
        if list.debug() {
            Con_Print(c"^2Starting to query servers early (got EOT from all masters)\n".as_ptr());
        }
    }
}

/// NetConn_ClientParsePacket_ServerList_ParseQWList from where the master is known: `data` is a row of 6 bytes.
/// `status` is the state of the master, or null if it is unknown.
///
/// # Safety
/// As `xrs_net_slist_dp_masterlist`.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_qw_masterlist(list: &List, data: *const u8, length: c_int, status: *mut u8, name: *const c_char) {
    list.count_master_reply();
    if let Some(s) = status.as_mut() {
        *s = RESPONSE;
    }
    if list.consoleoutput() || list.debug() {
        Con_Printf(c"^5Received QuakeWorld server list from %s\n".as_ptr(), name);
    }
    for server in core::slice::from_raw_parts(data, length.max(0) as usize).chunks_exact(6) {
        let port = port(&server[4..6]);
        if server[..4] == [0xff; 4] || port == 0 {
            break;
        }
        let mut text = [0u8; 32];
        let len = ip4(&mut text, &server[..4], port);
        if list.verbose() {
            Con_Printf(c"Requesting info from QuakeWorld server %s\n".as_ptr(), text.as_ptr());
        }
        if !list.prepare_query(super::channel::PROTOCOL_QUAKEWORLD as c_int, &text[..len], false) {
            break;
        }
    }
}
