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

//! Servers' answers to our queries: the ping, what the server says about itself, and the two lines the console and
//! the engine's menu show.

use super::engine::*;
use super::infostring::value;
use super::md4::{base64_hash, hmac_md4};
use super::slist::{chars, Entry, List, PROTOCOL_DARKPLACES7};
use super::text::{atoi, cstr, hex_u64, strlcpy, to_int, until_nul, Print};
use core::ffi::{c_char, c_int, CStr};

const FUNC: &CStr = c"NetConn_ClientParsePacket";
/// MAX_INPUTLINE-1, the longest value of an info string
const LONGEST: usize = 16383;

/// NetConn_ClientParsePacket_ServerList_ProcessReply: finds or adds the server and works out its ping. `challenge` is
/// what a DarkPlaces server sends back of our query: 22 characters of a hash of the time, and the time in hex; this
/// way the ping is right even with several queries on the way, and a server can't make itself look closer.
/// None if the reply doesn't count.
unsafe fn process_reply(list: &List, address: &[u8], challenge: Option<&[u8]>) -> Option<usize> {
    let i = match list.find(address) {
        Some(i) => i,
        None => {
            if list.debug() {
                Con_Printf(c"^6Received reply from unlisted %sserver %s\n".as_ptr(), if challenge.is_some() { c"DarkPlaces " } else { c"" }.as_ptr(), chars(address));
            }
            if list.full() {
                return None;
            }
            let entry = list.add(address, c"NetConn_ClientParsePacket_ServerList_ProcessReply");
            // the answer to the broadcast
            entry.querytime = *list.masterquerytime;
            entry.protocol = if challenge.is_some() { PROTOCOL_DARKPLACES7 } else { super::channel::PROTOCOL_QUAKEWORLD as c_int };
            if list.consoleoutput() {
                Con_Printf(c"querying %s\n".as_ptr(), chars(address));
            }
            list.count() - 1
        }
    };
    let entry = &mut *list.entry(i);

    // host.realtime as it would be if it was updated now
    let now = *list.realtime + (Sys_DirtyTime() - *list.dirtytime);
    let ping = match challenge {
        Some(c) => {
            // (the C reads old memory for the time of a shorter one, but the hash of that never matches either)
            let (sent, time) = c.split_at_checked(22)?;
            let time = hex_u64(time);
            if base64_hash(&hmac_md4(&*list.querykey, &time.to_ne_bytes()))[..] != *sent {
                return None;
            }
            (now * 1000.0 - time as f64) as f32
        }
        None => (1000.0 * (now - entry.querytime)) as f32,
    };
    let old = entry.info.ping;
    if ping <= 0.0 || ping > *list.maxping || (old != 0 && ping > old.wrapping_add(100) as f32) {
        return None;
    }
    // 0 is "no data"
    let ping = if ping < 1.0 { 1.0 } else { ping };
    if old != 0 {
        entry.info.ping = to_int((old as f32 + ping) as f64 * 0.5 + 0.5);
    } else {
        entry.info.ping = to_int(ping as f64 + 0.5);
        *list.serverreplycount += 1;
    }
    entry.responded = true;
    Some(i)
}

/// NetConn_ClientParsePacket_ServerList_UpdateCache: the texts for the console and the menu, and the server's place
unsafe fn update_cache(list: &List, i: usize) {
    let entry = &mut *list.entry(i);
    let info = &entry.info;
    let ping_color = if info.ping >= 300 { b"1" } else if info.ping >= 200 { b"3" } else { b"7" };
    let player_color = if info.numhumans > 0 && info.numhumans < info.maxplayers {
        if info.numhumans >= 4 { b"7" } else { b"3" }
    } else {
        b"1"
    };
    // ^%c%5.0f^7 ^%c%3u^7/%3u %-65.65s
    let mut p = Print::new(&mut entry.line1);
    p.put(b"^").put(ping_color);
    if info.ping != 0 {
        p.int(info.ping as f32 as i64, 5);
    } else {
        p.put(b"  inf"); // timed out, but the list is paused
    }
    p.put(b"^7 ^").put(player_color).int(info.numplayers as u32 as i64, 3).put(b"^7/").int(info.maxplayers as u32 as i64, 3);
    p.put(b" ").left(until_nul(&info.name), 65);
    entry.line1_len = p.finish() as u32;
    // ^4%-21.21s %-19.19s ^%c%-17.17s^4 %-20.20s
    let mut p = Print::new(&mut entry.line2);
    p.put(b"^4").left(until_nul(&info.cname), 21).put(b" ").left(until_nul(&info.game), 19);
    p.put(if list.compatible(info.gameversion) { b" ^4" } else { b" ^1" });
    p.left(until_nul(&info.mod_), 17).put(b"^4 ").left(until_nul(&info.map), 20);
    entry.line2_len = p.finish() as u32;

    if !list.paused() {
        list.remove(i);
        list.insert(i);
    }
    if list.consoleoutput() {
        let entry = list.entry(i);
        Con_Printf(c"%s\n%s\n".as_ptr(), chars(&(*entry).line1), chars(&(*entry).line2));
    }
}

/// InfoString_GetValue into a field: the length; bytes behind the terminator stay
fn field(s: &[u8], key: &[u8], out: &mut [u8]) -> u32 {
    let v = value(s, key, out.len() - 1);
    out[..v.len()].copy_from_slice(v);
    out[v.len()] = 0;
    v.len() as u32
}

fn number(s: &[u8], key: &[u8], missing: c_int) -> c_int {
    let v = value(s, key, LONGEST);
    if v.is_empty() { missing } else { atoi(v) }
}

/// a DarkPlaces server's info string
fn darkplaces_info(entry: &mut Entry, s: &[u8]) {
    let info = &mut entry.info;
    info.game_len = field(s, b"gamename", &mut info.game);
    info.mod_len = field(s, b"modname", &mut info.mod_);
    info.map_len = field(s, b"mapname", &mut info.map);
    info.name_len = field(s, b"hostname", &mut info.name);
    info.qcstatus_len = field(s, b"qcstatus", &mut info.qcstatus);
    info.protocol = number(s, b"protocol", -1);
    info.numplayers = number(s, b"clients", 0);
    info.numbots = number(s, b"bots", -1);
    info.maxplayers = number(s, b"sv_maxclients", 0);
    info.gameversion = number(s, b"gameversion", 0);
    info.numhumans = info.numplayers.wrapping_sub(info.numbots.max(0));
    info.freeslots = info.maxplayers.wrapping_sub(info.numplayers);
}

/// statusResponse, infoResponse, or a QuakeWorld server's status
pub const STATUS: c_int = 0;
pub const INFO: c_int = 1;
pub const QUAKEWORLD: c_int = 2;

/// A server's reply; `text` is the packet behind the word that says which `kind` it is.
///
/// # Safety
/// `list` points to the engine's globals, `address` is NUL-terminated, `text` has `length` bytes. This writes to it.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_reply(list: &List, kind: c_int, address: *const c_char, text: *mut u8, length: c_int) {
    let s = core::slice::from_raw_parts_mut(text, length.max(0) as usize);
    let challenge = if kind == QUAKEWORLD { None } else { Some(value(s, b"challenge", LONGEST)) };
    let Some(i) = process_reply(list, cstr(address), challenge) else { return };
    let entry = &mut *list.entry(i);
    // the players are behind the first line, one per line
    let line_end = until_nul(s).iter().position(|&c| c == b'\n');

    match kind {
        STATUS => {
            let info = &mut entry.info;
            if let Some(end) = line_end {
                s[end] = 0;
                info.players_len = strlcpy(&mut info.players, until_nul(&s[end + 1..]), FUNC);
            } else {
                Con_Printf(c"statusResponse without players block?\n".as_ptr());
                info.players[0] = 0;
                info.players_len = 0;
            }
            darkplaces_info(entry, s);
        }
        INFO => {
            entry.info.players[0] = 0;
            entry.info.players_len = 0;
            darkplaces_info(entry, s);
        }
        _ => {
            let info = &mut entry.info;
            strlcpy(&mut info.game, b"QuakeWorld", FUNC);
            info.mod_len = field(s, b"*gamedir", &mut info.mod_);
            info.map_len = field(s, b"map", &mut info.map);
            info.name_len = field(s, b"hostname", &mut info.name);
            info.protocol = 0;
            info.maxplayers = number(s, b"maxclients", 0);
            info.gameversion = number(s, b"gameversion", 0);
            let players = line_end.map_or(0, |end| s[end + 1..].iter().filter(|&&c| c == b'\n').count());
            info.numplayers = players as c_int;
            info.numhumans = players as c_int;
        }
    }
    update_cache(list, i);
}

/// ProcessReply without a challenge, for a NetQuake server's answer (netconn.c reads its fields): the entry or -1
///
/// # Safety
/// As `xrs_net_slist_reply`.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_process_reply(list: &List, address: *const c_char) -> c_int {
    process_reply(list, cstr(address), None).map_or(-1, |i| i as c_int)
}

/// NetConn_ClientParsePacket_ServerList_UpdateCache
///
/// # Safety
/// `list` points to the engine's globals, entry `i` exists.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_update_cache(list: &List, i: c_int) {
    update_cache(list, i as usize);
}

/// ServerList_BuildDPServerQuery: the question to a DarkPlaces server, with the hashed time it will send back
///
/// # Safety
/// `key` is the list's query key, `out` has `size` bytes and `size` is not 0.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_query(key: &[u8; 12], out: *mut u8, size: usize, querytime: f64) {
    // cut, not rounded, or a small ping could become 0
    let time = (querytime * 1000.0) as u64;
    let hash = base64_hash(&hmac_md4(key, &time.to_ne_bytes()));
    let mut p = Print::new(core::slice::from_raw_parts_mut(out, size));
    p.put(b"\xff\xff\xff\xffgetstatus ").put(&hash).hex(time).finish();
}
