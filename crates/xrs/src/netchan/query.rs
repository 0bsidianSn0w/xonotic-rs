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

//! Asking for servers: the master servers, the local network, and then each server in the list, a few per frame and
//! several times. And the other direction, our own server's heartbeat to the masters.

use super::address::{Address, INET4, INET6};
use super::channel::PROTOCOL_QUAKEWORLD;
use super::engine::*;
use super::reply::xrs_net_slist_query;
use super::server::challenge_string;
use super::slist::{chars, List, PROTOCOL_DARKPLACES7, TOTAL};
use super::sockets::write_bytes;
use super::state::{address_text, net, resolve, Control, Menu};
use super::text::{cstr, strlcpy, until_nul, Print};
use crate::msg::token::xrs_com_parsetoken_console;
use crate::msg::write::c_int_f64;
use core::ffi::{c_char, c_int, c_uint};

const DPMASTER_PORT: c_int = 27950;
const QWMASTER_PORT: c_int = 27000;

// CCREQ_*, and the version they carry (NET_PROTOCOL_VERSION)
const CCREQ_SERVER_INFO: u8 = 2;
pub const PROTOCOL_VERSION: u8 = 3;

// serverlist_querystage, a bit field
const STAGE_DPMASTERS: u8 = 1;
const STAGE_QWMASTERS: u8 = 2;
const STAGE_SERVERS: u8 = 4;

// dpmasterstatus and qwmasterstatus; 0: not asked, 3: the end was received
const QUERY: u8 = 1;
const RESPONSE: u8 = 2;

const QUAKEWORLD_STATUS: &[u8] = b"\xff\xff\xff\xffstatus\n";

/// ServerList_BuildDPServerQuery: the question and its length
unsafe fn server_query(menu: &Menu, time: f64) -> ([u8; 53], usize) {
    let mut query = [0u8; 53];
    xrs_net_slist_query(&*menu.querykey, query.as_mut_ptr(), query.len(), time);
    let len = until_nul(&query).len();
    (query, len)
}

/// Sends `request` to every master of this kind from the sockets that can reach it, and puts the favorites into the
/// list for each socket.
unsafe fn query_masters(menu: &Menu, quakeworld: bool) {
    let net = net();
    let list = menu.list;
    let (name, port, protocol) = if quakeworld { (c"QW", QWMASTER_PORT, PROTOCOL_QUAKEWORLD as c_int) } else { (c"DP", DPMASTER_PORT, PROTOCOL_DARKPLACES7) };
    for socket in net.cl_sockets.iter() {
        let kind = (*socket).kind;
        let mut buffer = [0u8; 256];
        let request: &[u8] = if quakeworld {
            b"c\n\0" // with the terminator
        } else {
            let (command, options): (&[u8], &[u8]) = if kind == INET6 { (b"getserversExt ", b" ipv4 ipv6") } else { (b"getservers ", b"") };
            let mut p = Print::new(&mut buffer);
            p.put(b"\xff\xff\xff\xff").put(command).put(cstr(*menu.gamename)).put(b" ").int(PROTOCOL_VERSION as i64, 0).put(b" empty full").put(options).finish();
            until_nul(&buffer)
        };

        let ask = |i: usize, master: super::state::Cvar| {
            if master.is_empty() {
                return;
            }
            let Some(address) = resolve(master.string(), port).filter(|a| a.kind == kind) else { return };
            if list.consoleoutput() || list.debug() {
                Con_Printf(c"Querying %s master %s (resolved from %s)\n".as_ptr(), name.as_ptr(), chars(&address_text(&address)), master.string());
            }
            *menu.masterquerycount += 1;
            write_bytes(socket, request, &address);
            let status = if quakeworld { menu.qwmasterstatus() } else { menu.dpmasterstatus() };
            status[i] = QUERY;
        };
        if quakeworld {
            menu.qwmasters().enumerate().for_each(|(i, m)| ask(i, m));
        } else {
            net.dpmasters().enumerate().for_each(|(i, m)| ask(i, m));
        }

        for i in 0..*list.favorite_count as usize {
            let favorite = &(&*list.favorites)[i];
            let mut text = [0u8; 128];
            if favorite.kind == kind && favorite.print(&mut text, true) != 0 {
                list.prepare_query(protocol, until_nul(&text), true);
            }
        }
    }
}

/// NetConn_QueryMasters
///
/// # Safety
/// Called by the engine's main thread, built with CONFIG_MENU.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_query_masters(querydp: bool, queryqw: bool) {
    let Some(menu) = net().menu() else { return };
    if menu.list.full() {
        return;
    }
    menu.dpmasterstatus().fill(0);
    menu.qwmasterstatus().fill(0);
    if querydp {
        query_masters(menu, false);
    }
    if queryqw {
        query_masters(menu, true);
    }
    if *menu.masterquerycount == 0 {
        Con_Print(c"^1Unable to query master servers, no suitable network sockets active.\n".as_ptr());
        net().connect_status(c"No network");
    }
}

/// ServerList_QueryList: starts a new list, or asks everybody in it again
///
/// # Safety
/// As `xrs_net_query_masters`.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_query_list(resetcache: bool, querydp: bool, queryqw: bool, consoleoutput: bool) {
    let net = net();
    let Some(menu) = net.menu() else { return };
    let list = menu.list;
    if resetcache {
        *list.serverquerycount = 0;
        *list.serverreplycount = 0;
        *list.viewcount = 0;
        xrs_net_slist_clear();
    } else {
        if *list.querystage() != 0 {
            if list.debug() {
                Con_Printf(c"^3Ignoring server list refresh request: already refreshing!\n".as_ptr());
            }
            // without `responded` live servers would time out now
            return;
        }
        for i in 0..list.count() {
            (*list.entry(i)).responded = false;
        }
    }
    *list.querystage() = if querydp { STAGE_DPMASTERS } else { 0 } | if queryqw { STAGE_QWMASTERS } else { 0 };
    *menu.masterquerycount = 0;
    *list.masterreplycount = 0;
    *list.consoleoutput = consoleoutput;
    if list.debug() {
        let kinds = if querydp && queryqw { c"DP and QW" } else if querydp { c"DP" } else { c"QW" };
        Con_Printf(c"^2Querying %s master, favourite and LAN servers, reset=%u\n".as_ptr(), kinds.as_ptr(), resetcache as c_uint);
    }

    xrs_net_query_masters(querydp, queryqw);

    // a new key for the hashed times, but not while servers are asked
    if *list.querystage() == 0 {
        challenge_string(&mut *menu.querykey);
    }

    // looking up the masters may have taken a while
    *menu.masterquerytime = net.realtime_now();
    let (query, len) = server_query(menu, *menu.masterquerytime);

    // The local network, IPv4 only. Servers on other ports than the default one aren't found.
    let Some(broadcast) = resolve(c"255.255.255.255".as_ptr(), 26000) else { return };
    for socket in net.cl_sockets.iter().filter(|&s| (*s).kind == INET4) {
        if querydp {
            Control::new(net.env.cl_message, CCREQ_SERVER_INFO).string(c"QUAKE".as_ptr()).bytes([PROTOCOL_VERSION]).send(socket, &broadcast);
            write_bytes(socket, &query[..len], &broadcast);
        }
        if queryqw {
            write_bytes(socket, QUAKEWORLD_STATUS, &broadcast);
        }
    }
}

/// Tells which masters didn't answer (completely).
unsafe fn report_masters(menu: &Menu) {
    // Without a connection every IPv6 master would be missing, so those are left out.
    let not_ipv6 = |name: *const c_char| resolve(name, DPMASTER_PORT).is_some_and(|a| a.kind != INET6);
    for (i, master) in net().dpmasters().enumerate() {
        match menu.dpmasterstatus()[i] {
            QUERY => {
                if menu.list.debug() || not_ipv6(master.string()) {
                    Con_Printf(c"^3WARNING: dpmaster %s query timed out\n".as_ptr(), master.string());
                }
            }
            RESPONSE => Con_Printf(c"^3WARNING: dpmaster %s list incomplete (packet loss)\n".as_ptr(), master.string()),
            _ => {}
        }
    }
    for (i, master) in menu.qwmasters().enumerate() {
        // (their lists have no end mark)
        if menu.qwmasterstatus()[i] == QUERY && not_ipv6(master.string()) {
            Con_Printf(c"^3WARNING: qwmaster %s query timed out\n".as_ptr(), master.string());
        }
    }
}

/// One pass of questions, from where the last frame stopped. False if there is more to do.
unsafe fn query_servers(menu: &Menu, now: f64, maxqueries: c_uint) -> bool {
    let list = menu.list;
    let (query, len) = server_query(menu, now);
    let mut queries: c_uint = 0;
    while (*menu.server as usize) < list.count() {
        let entry = list.entry(*menu.server as usize);
        let quakeworld = (*entry).protocol == PROTOCOL_QUAKEWORLD as c_int;
        // A QuakeWorld server's answer doesn't say to which question it belongs, so those have to be far enough apart.
        let interval = if quakeworld { menu.timeout } else { menu.interval };
        if queries >= maxqueries || now <= (*entry).querytime + interval.value() as f64 {
            return false;
        }
        let mut address = Address { kind: 0, port: 0, storage: [0; 256] };
        LHNETADDRESS_FromString(&mut address, chars(&(*entry).info.cname), 0);
        let request = if quakeworld { QUAKEWORLD_STATUS } else { &query[..len] };
        for socket in net().cl_sockets.iter() {
            write_bytes(socket, request, &address);
        }
        (*entry).querytime = now;
        queries += 1;
        if list.consoleoutput() {
            Con_Printf(c"querying %25s (%i. try)\n".as_ptr(), chars(&(*entry).info.cname), (*menu.pass + 1) as c_int);
        }
        *menu.server += 1;
    }
    true
}

/// The last pass: servers that never answered leave the view. False if one still has time.
unsafe fn time_out_servers(menu: &Menu, now: f64) -> bool {
    let list = menu.list;
    while (*menu.server as usize) < list.count() {
        let i = *menu.server as usize;
        let entry = list.entry(i);
        // (a ping is from the last refresh)
        if !(*entry).responded && (*entry).info.ping != 0 {
            if now <= (*entry).querytime + (menu.maxping.value() / 1000.0) as f64 {
                return false;
            }
            *list.serverreplycount = (*list.serverreplycount).wrapping_sub(1);
            if !list.paused() {
                if list.debug() {
                    Con_Printf(c"^3Removing timed out server %s from viewlist\n".as_ptr(), chars(&(*entry).info.cname));
                }
                list.remove(i);
            }
            // if paused, this takes it out later
            (*entry).info.ping = 0;
        }
        *menu.server += 1;
    }
    true
}

/// NetConn_QueryQueueFrame
///
/// # Safety
/// As `xrs_net_query_masters`.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_query_frame() {
    if let Some(menu) = net().menu() {
        if *menu.list.querystage() != 0 {
            query_frame(menu, menu.list);
        }
    }
}

unsafe fn query_frame(menu: &Menu, list: &List) {
    let passes = menu.maxtries.integer().clamp(1, 8) as c_uint;
    // the frame may have stalled; pings need the real time
    let now = net().realtime_now();

    if *list.querystage() < STAGE_SERVERS {
        // the masters have this long to answer, and their packets don't disturb the pings
        if now < *menu.masterquerytime + menu.timeout.value() as f64 {
            return;
        }
        report_masters(menu);
        *list.querystage() = STAGE_SERVERS;
    }

    *menu.querycounter += *menu.realframetime * menu.queriespersecond.value() as f64;
    // (not clamp: the limit can be negative, and becomes a large number then, as in the C)
    let due = c_int_f64(*menu.querycounter);
    let maxqueries = if due >= 0 { due.min(menu.queriesperframe.integer()) } else { 0 } as c_uint;
    *menu.querycounter -= maxqueries as f64;
    if maxqueries == 0 {
        return;
    }

    let done = if *menu.pass < passes { query_servers(menu, now, maxqueries) } else { time_out_servers(menu, now) };
    if !done {
        return;
    }
    *menu.pass += 1;
    *menu.server = 0;
    if *menu.pass == passes {
        if list.debug() {
            let asked = |status: &[u8]| status.iter().filter(|&&s| s != 0).count() as c_int;
            Con_Printf(c"^2Finished querying %i DP %i QW masters and %i servers in %f seconds\n".as_ptr(), asked(menu.dpmasterstatus()), asked(menu.qwmasterstatus()), list.count() as c_int, now - *menu.masterquerytime);
        }
    } else if *menu.pass > passes {
        // finished until the next refresh
        *list.querystage() = 0;
        *menu.pass = 0;
        if list.debug() && list.count() != 0 {
            Con_Printf(c"^4Finished checking server timeouts in %f\n".as_ptr(), now - (*list.entry(list.count() - 1)).querytime);
        }
        if list.count() >= TOTAL {
            Con_Printf(c"^1ERROR: too many servers, some will not be listed!\n".as_ptr());
        }
    }
}

/// ServerList_ResetMasks
///
/// # Safety
/// As `xrs_net_query_masters`.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_reset_masks(list: &List) {
    for masks in [list.andmasks, list.ormasks] {
        core::ptr::write_bytes(masks, 0, 1);
        for m in &mut *masks {
            // -1 lets every server pass
            m.info.numbots = -1;
        }
    }
}

/// ServerList_GetPlayerStatistics
///
/// # Safety
/// As `xrs_net_query_masters`.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_statistics(list: &List, players: &mut c_uint, maxplayers: &mut c_uint) {
    (*players, *maxplayers) = (0, 0);
    for i in 0..list.count() {
        let info = &(*list.entry(i)).info;
        if info.ping != 0 {
            *players = players.wrapping_add(info.numhumans as c_uint);
            *maxplayers = maxplayers.wrapping_add(info.maxplayers as c_uint);
        }
    }
}

/// NetConn_UpdateFavorites_c: `text` is a list of addresses and of keys, 44 characters without a dot
///
/// # Safety
/// As `xrs_net_query_masters`; `text` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_favorites(list: &List, mut text: *const c_char) {
    let net = net();
    let (addresses, keys) = (&mut *list.favorites, &mut *list.favorites_idfp);
    *list.favorite_count = 0;
    *list.favorite_idfp_count = 0;
    while (*list.favorite_count as usize) < addresses.len() && xrs_com_parsetoken_console(&mut text, net.token, net.token_len) {
        let token = cstr(net.token);
        if token.len() == 44 && token[0] != b'[' && !token.contains(&b'.') {
            // (the C doesn't look whether there is room, and writes behind the array)
            if let Some(key) = keys.get_mut(*list.favorite_idfp_count as usize) {
                strlcpy(key, token, c"NetConn_UpdateFavorites_c");
                *list.favorite_idfp_count += 1;
            }
        } else if LHNETADDRESS_FromString(&mut addresses[*list.favorite_count as usize], net.token, 26000) != 0 {
            *list.favorite_count += 1;
        }
    }
}

/// NetConn_Heartbeat: tells the masters that our server exists. `priority` 0: if it is time, 1: a client came, so
/// within 30 seconds, 2: now.
///
/// # Safety
/// Called by the thread that runs the server.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_heartbeat(priority: c_int) {
    let net = net();
    let next = &mut *net.nextheartbeattime;
    if priority == 1 && *next > net.realtime() + 30.0 {
        *next = net.realtime() + 30.0;
    }
    // Not so often that it is abuse, and not so rarely that the masters (300 seconds) forget us.
    let period = net.sv_heartbeatperiod;
    if period.value() < 30.0 {
        period.set(30.0);
    }
    if period.value() > 270.0 {
        period.set(270.0);
    }
    if *net.sv_active && net.sv_public.integer() > 0 && net.client_count() >= 2 && (priority > 1 || net.realtime() > *next) {
        *next = net.realtime() + period.value() as f64;
        for master in net.dpmasters().filter(|m| !m.is_empty()) {
            let Some(address) = resolve(master.string(), DPMASTER_PORT) else { continue };
            let socket = net.sv_sockets.choose(address.kind);
            if !socket.is_null() {
                write_bytes(socket, b"\xff\xff\xff\xffheartbeat DarkPlaces\n", &address);
            }
        }
    }
}
