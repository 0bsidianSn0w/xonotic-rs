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

//! NetQuake's control messages on the server: connecting, and questions about the server, its players and its rules.
//! Only for the protocols whose clients use them, so that others can't be used to flood somebody with the answers.

use super::engine::*;
use super::query::{xrs_net_heartbeat, PROTOCOL_VERSION};
use super::server::From;
use super::slist::chars;
use super::state::{address_text, Control, Net, Received};
use super::text::{cstr, strlcpy, until_nul};
use super::rcon;
use crate::msg::write::c_int_f64;
use core::ffi::{c_int, CStr};

const CCREQ_CONNECT: c_int = 1;
const CCREQ_SERVER_INFO: c_int = 2;
const CCREQ_PLAYER_INFO: c_int = 3;
const CCREQ_RULE_INFO: c_int = 4;
const CCREQ_RCON: c_int = 5;

const CCREP_ACCEPT: u8 = 0x81;
const CCREP_REJECT: u8 = 0x82;
const CCREP_SERVER_INFO: u8 = 0x83;
const CCREP_PLAYER_INFO: u8 = 0x84;
const CCREP_RULE_INFO: u8 = 0x85;

const FUNC: &CStr = c"NetConn_ServerParsePacket";

/// PROTOCOL_DARKPLACES3 (6), 2, 1, QUAKEDP, NEHAHRAMOVIE and QUAKE (11), and NEHAHRABJP to NEHAHRABJP3 (13 to 15)
pub unsafe fn enabled(net: &Net) -> bool {
    matches!(*net.sv_protocol, 6..=11 | 13..=15) && !net.encryption_required()
}

unsafe fn reject(net: &Net, from: &From, reason: &CStr) {
    Control::new(net.env.sv_message, CCREP_REJECT).string(reason.as_ptr()).send(from.socket, from.peer);
}

unsafe fn accept(net: &Net, from: &From, conn: &super::channel::NetConn) {
    let port = (*(conn.mysocket as *const super::address::Address)).port();
    Control::new(net.env.sv_message, CCREP_ACCEPT).long(port).send(from.socket, from.peer);
}

unsafe fn connect(net: &Net, from: &mut From, m: &mut Received) {
    let extra = net.developer_extra.integer() != 0;
    let debug = |text: &CStr| {
        if extra {
            Con_DPrintf(text.as_ptr(), from.chars());
        }
    };
    debug(c"Datagram_ParseConnectionless: received CCREQ_CONNECT from %s.\n");
    if !from.allowed(net, -2) {
        let reason = net.sv_public_rejectreason.string();
        if extra {
            Con_DPrintf(c"Datagram_ParseConnectionless: sending CCREP_REJECT \"%s\" to %s.\n".as_ptr(), reason, from.chars());
        }
        Control::new(net.env.sv_message, CCREP_REJECT).text(reason).string(c"\n".as_ptr()).send(from.socket, from.peer);
        return;
    }
    let game = cstr(m.string(net.sv_readstring));
    let version = m.byte();
    if game != b"QUAKE" || version != PROTOCOL_VERSION as c_int {
        debug(c"Datagram_ParseConnectionless: sending CCREP_REJECT \"Incompatible version.\" to %s.\n");
        return reject(net, from, c"Incompatible version.\n");
    }

    // a repeated request, or somebody who comes back: they keep what they have
    if let Some((client, conn)) = from.known_client(net) {
        let crypto = Crypto_ServerGetInstance(&mut *(from.peer as *const _ as *mut _));
        if (!crypto.is_null() && (*crypto).authenticated) || conn.crypto.authenticated {
            if extra {
                Con_Printf(c"Datagram_ParseConnectionless: sending CCREP_REJECT \"Attempt to downgrade crypto.\" to %s.\n".as_ptr(), from.chars());
            }
            return reject(net, from, c"Attempt to downgrade crypto.\n");
        }
        debug(c"Datagram_ParseConnectionless: sending duplicate CCREP_ACCEPT to %s.\n");
        accept(net, from, conn);
        if client.begun() {
            SV_SendServerinfo(client.0);
        }
        return;
    }

    if from.connects_too_often(net) {
        return;
    }
    for (i, client) in net.clients() {
        if client.active() {
            continue;
        }
        let conn = NetConn_Open(from.socket, from.peer);
        client.set_connection(conn);
        if conn.is_null() {
            continue;
        }
        strlcpy(&mut (*conn).address, until_nul(&from.text), FUNC);
        debug(c"Datagram_ParseConnectionless: sending CCREP_ACCEPT to %s.\n");
        accept(net, from, &*conn);
        SV_ConnectClient(i, conn);
        xrs_net_heartbeat(1);
        return;
    }
    debug(c"Datagram_ParseConnectionless: sending CCREP_REJECT \"Server is full.\" to %s.\n");
    reject(net, from, c"Server is full.\n");
}

unsafe fn server_info(net: &Net, from: &From, m: &mut Received) {
    if cstr(m.string(net.sv_readstring)) != b"QUAKE" {
        return;
    }
    if net.developer_extra.integer() != 0 {
        Con_DPrintf(c"Datagram_ParseConnectionless: sending CCREP_SERVER_INFO to %s.\n".as_ptr(), from.chars());
    }
    let clients = net.clients().filter(|(_, c)| c.active()).count();
    Control::new(net.env.sv_message, CCREP_SERVER_INFO)
        .string(chars(&address_text(&*from.socket)))
        .string(net.hostname.string())
        .string(net.sv_worldbasename)
        .bytes([clients as u8, net.client_count() as u8, PROTOCOL_VERSION])
        .send(from.socket, from.peer);
}

unsafe fn player_info(net: &Net, from: &From, m: &mut Received) {
    let number = m.byte();
    // (-1 if there is none in the packet)
    let Some((_, client)) = usize::try_from(number).ok().and_then(|n| net.clients().filter(|(_, c)| c.active()).nth(n)) else { return };
    let conn = client.connection();
    let address = if conn.is_null() {
        c"botclient".as_ptr()
    } else if net.sv_status_privacy.integer() != 0 {
        c"hidden".as_ptr()
    } else {
        chars(&(*conn).address)
    };
    Control::new(net.env.sv_message, CCREP_PLAYER_INFO)
        .bytes([number as u8])
        .string(client.name())
        .long(client.colors())
        .long(client.frags())
        .long(c_int_f64(net.realtime() - client.connecttime()))
        .string(address)
        .send(from.socket, from.peer);
}

/// One cvar for one question. There is no flood check, as a client asks for one after the other.
unsafe fn rule_info(net: &Net, from: &From, m: &mut Received) {
    let mut value = core::ptr::null();
    let name = xrs_net_rule_after(m.string(net.sv_readstring), &mut value);
    let mut reply = Control::new(net.env.sv_message, CCREP_RULE_INFO);
    if !name.is_null() {
        reply.string(name).string(value);
    }
    reply.send(from.socket, from.peer);
}

/// a control message; `data` is behind the header
pub unsafe fn parse(net: &Net, data: &[u8], mut from: From) {
    let mut m = Received::new(net.env.sv_message, data);
    let request = m.byte();
    let received = |text: &CStr| {
        if net.developer_extra.integer() != 0 {
            Con_DPrintf(text.as_ptr(), chars(&from.text));
        }
    };
    match request {
        CCREQ_CONNECT => connect(net, &mut from, &mut m),
        CCREQ_SERVER_INFO => {
            received(c"Datagram_ParseConnectionless: received CCREQ_SERVER_INFO from %s.\n");
            if from.allowed(net, -1) && !from.asks_too_often(net) {
                server_info(net, &from, &mut m);
            }
        }
        CCREQ_PLAYER_INFO => {
            received(c"Datagram_ParseConnectionless: received CCREQ_PLAYER_INFO from %s.\n");
            if from.allowed(net, -1) && !from.asks_too_often(net) {
                player_info(net, &from, &mut m);
            }
        }
        CCREQ_RULE_INFO => {
            received(c"Datagram_ParseConnectionless: received CCREQ_RULE_INFO from %s.\n");
            if from.allowed(net, -1) {
                rule_info(net, &from, &mut m);
            }
        }
        CCREQ_RCON => {
            received(c"Datagram_ParseConnectionless: received CCREQ_RCON from %s.\n");
            if net.rcon_secure.integer() == 0 {
                let (mut password, mut command) = ([0u8; 2048], [0u8; 2048]);
                strlcpy(&mut password, cstr(m.string(net.sv_readstring)), FUNC);
                let len = strlcpy(&mut command, cstr(m.string(net.sv_readstring)), FUNC) as usize;
                // (sv_message stays as it is: the reply may use it)
                return rcon::run(net, &mut from, rcon::PLAINTEXT, chars(&password), &command[..=len], &[], true);
            }
        }
        _ => {}
    }
    SZ_Clear(net.env.sv_message);
}
