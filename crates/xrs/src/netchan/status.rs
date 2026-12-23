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

//! The server's answer to getinfo and getstatus (NetConn_BuildStatusResponse), which master servers, server browsers
//! and players see. netconn.c collects the values, the text is made here.

use super::text::{cstr, to_int, Print};
use core::ffi::{c_char, c_int};

/// xrs_netstatus_t of netconn.c. Null texts are missing ones.
#[repr(C)]
pub struct Status {
    gamename: *const c_char,
    modname: *const c_char,
    mapname: *const c_char,
    hostname: *const c_char,
    /// the QuakeC global
    worldstatus: *const c_char,
    /// from the query, sent back
    challenge: *const c_char,
    /// the server's keys
    blind_id: *const c_char,
    gameversion: c_int,
    maxclients: c_int,
    clients: c_int,
    bots: c_int,
    protocol: c_int,
    /// with the players
    full: bool,
}

/// xrs_netstatusclient_t of netconn.c
#[repr(C)]
pub struct Client {
    name: *const c_char,
    /// the QuakeC field; shown instead of the frags
    status: *const c_char,
    /// " 1" in team games, or empty
    team: *const c_char,
    /// seconds
    ping: f32,
    frags: c_int,
    bot: bool,
}

unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    if s.is_null() { b"" } else { cstr(s) }
}

/// Copies `s` without the characters `drop` names, cut to 255.
fn clean<'a>(out: &'a mut [u8; 255], s: &[u8], drop: impl Fn(u8) -> bool) -> &'a [u8] {
    let mut len = 0;
    for (o, &c) in out.iter_mut().zip(s.iter().filter(|&&c| !drop(c))) {
        *o = c;
        len += 1;
    }
    &out[..len]
}

/// The first line and the info string: the length, or -1 if they don't fit.
///
/// # Safety
/// The texts of `status` are NUL-terminated or null, `out` has `size` bytes and `size` is not 0.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_status_info(status: &Status, out: *mut u8, size: usize) -> c_int {
    let mut buf = [0u8; 255];
    let qcstatus = clean(&mut buf, text(status.worldstatus), |c| matches!(c, b'\\' | b'\n'));
    let mut p = Print::new(core::slice::from_raw_parts_mut(out, size));
    p.put(if status.full { b"\xff\xff\xff\xffstatusResponse\n" } else { b"\xff\xff\xff\xffinfoResponse\n" });
    p.put(b"\\gamename\\").put(text(status.gamename)).put(b"\\modname\\").put(text(status.modname));
    p.put(b"\\gameversion\\").int(status.gameversion as i64, 0).put(b"\\sv_maxclients\\").int(status.maxclients as i64, 0);
    p.put(b"\\clients\\").int(status.clients as i64, 0).put(b"\\bots\\").int(status.bots as i64, 0);
    p.put(b"\\mapname\\").put(text(status.mapname)).put(b"\\hostname\\").put(text(status.hostname));
    p.put(b"\\protocol\\").int(status.protocol as i64, 0);
    if !qcstatus.is_empty() {
        p.put(b"\\qcstatus\\").put(qcstatus);
    }
    if !status.challenge.is_null() {
        p.put(b"\\challenge\\").put(text(status.challenge));
    }
    if !status.blind_id.is_null() {
        p.put(b"\\d0_blind_id\\").put(text(status.blind_id));
    }
    if status.full {
        p.put(b"\n");
    }
    p.finish()
}

/// Appends a player's line at `used` bytes. False if it doesn't fit: the whole answer is then turned into an
/// infoResponse, which has no players. `length` is that of the part before them.
///
/// # Safety
/// The texts of `client` are NUL-terminated or null, `out` has `size` bytes and holds `used` < `size` bytes of a
/// statusResponse.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_status_client(client: &Client, out: *mut u8, size: usize, used: &mut c_int, length: c_int) -> bool {
    let out = core::slice::from_raw_parts_mut(out, size);
    let (mut name, mut qcstatus) = ([0u8; 255], [0u8; 255]);
    let name = clean(&mut name, text(client.name), |c| matches!(c, b'"' | b'\\'));
    let qcstatus = clean(&mut qcstatus, text(client.status), |c| matches!(c, b'"' | b'\\' | b' ' | b'\t' | b'\r' | b'\n'));
    // cvttss2si of the float product
    let ping = if client.bot { 0 } else { to_int((client.ping * 1000.0) as f64).clamp(1, 9999) };

    // note: the team number is where the SoF2 protocol has it
    let mut p = Print::new(&mut out[*used as usize..]);
    if qcstatus.is_empty() {
        p.int(client.frags as i64, 0);
    } else {
        p.put(qcstatus);
    }
    p.put(b" ").int(ping as i64, 0).put(text(client.team)).put(b" \"").put(name).put(b"\"\n");
    let n = p.finish();
    if n >= 0 {
        *used += n;
        return true;
    }
    // "infoResponse" is two characters shorter. As in the C the terminator stays where it was, so the last two
    // characters appear twice.
    let length = length as usize;
    out[length] = 0;
    out[4..17].copy_from_slice(b"infoResponse\n");
    out.copy_within(19..length, 17);
    false
}
