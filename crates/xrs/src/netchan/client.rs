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

//! The client's packets outside of a connection (NetConn_ClientParsePacket and the start of NetConn_ClientFrame):
//! connecting, remote console replies, and the answers for the server list.
//!
//! Connecting asks for a challenge first, which DarkPlaces and QuakeWorld servers send, and falls back to NetQuake's
//! request; whichever the server answers decides the protocol.

use super::address::Address;
use super::channel::PROTOCOL_QUAKEWORLD;
use super::command::{Buffers, Command, MARK};
use super::engine::*;
use super::master::{xrs_net_slist_dp_masterlist, xrs_net_slist_qw_masterlist};
use super::md4::hmac_md4;
use super::query::{xrs_net_query_frame, PROTOCOL_VERSION};
use super::receive::xrs_net_receive;
use super::reply::{xrs_net_slist_process_reply, xrs_net_slist_reply, xrs_net_slist_update_cache, INFO, QUAKEWORLD, STATUS};
use super::slist::{chars, List};
use super::sockets::{write_bytes, xrs_net_read};
use super::state::{address_text, net, resolve, Control, Cvar, Menu, Net, Received, Socket, RCONS};
use super::text::{atoi, cstr, strlcpy, until_nul, Print};
use core::ffi::{c_char, c_int, c_uint, CStr};
use core::mem::MaybeUninit;

const FUNC: &CStr = c"NetConn_ClientParsePacket";

// protocolversion_t
const PROTOCOL_DARKPLACES3: c_uint = 6;
const PROTOCOL_QUAKE: c_uint = 11;

const CCREQ_CONNECT: u8 = 1;
const CCREP_ACCEPT: c_int = 0x81;
const CCREP_REJECT: c_int = 0x82;
const CCREP_SERVER_INFO: c_int = 0x83;
const CCREP_PLAYER_INFO: c_int = 0x84;
const CCREP_RULE_INFO: c_int = 0x85;
const CCREP_RCON: c_int = 0x86;

pub const GETCHALLENGE: &[u8] = b"\xff\xff\xff\xffgetchallenge";

/// the largest packet that is read: NET_HEADERSIZE+NET_MAXMESSAGE
pub const PACKET: usize = 8 + 65536;

/// who sent a packet, and to which of our sockets
struct From<'a> {
    socket: *mut Socket,
    peer: &'a mut Address,
    text: [u8; 128],
}

impl From<'_> {
    fn chars(&self) -> *const c_char {
        chars(&self.text)
    }

    fn name(&self) -> &[u8] {
        until_nul(&self.text)
    }

    unsafe fn reply(&self, data: &[u8]) {
        write_bytes(self.socket, data, self.peer);
    }

    /// QuakeWorld servers expect our view of their address, and the reconnect command uses it.
    unsafe fn tell_userinfo(&self) {
        let userinfo = net().userinfo;
        InfoString_SetValue(userinfo as *mut c_char, (*userinfo).len(), c"*ip".as_ptr(), self.chars());
    }
}

/// A challenge for a remote console command (rcon_secure 2) that waits for it: sends the command with the hash of both.
/// True if there was one.
unsafe fn answer_rcon_challenge(net: &Net, from: &From, challenge: &[u8]) -> bool {
    let commands = &mut *net.rcon_commands;
    let addresses = &*net.rcon_addresses;
    let waiting = |commands: &[[u8; super::state::LINE]; RCONS], i: usize| commands[i][0] != 0 && from.peer.same(&addresses[i]);
    let Some(i) = (0..RCONS).map(|j| (*net.rcon_ringpos as usize + j) % RCONS).find(|&i| waiting(commands, i)) else { return false };

    let mut signed = [0u8; 1500];
    Print::new(&mut signed).put(until_nul(challenge)).put(b" ").put(until_nul(&commands[i])).finish();
    let signed = until_nul(&signed);
    // of a list of passwords the first
    let password = cstr(net.rcon_password.string()).split(|&c| c == b' ').next().unwrap_or(b"");

    let mut packet = [0u8; 1500];
    packet[..29].copy_from_slice(b"\xff\xff\xff\xffsrcon HMAC-MD4 CHALLENGE ");
    packet[29..45].copy_from_slice(&hmac_md4(password, signed));
    packet[45] = b' ';
    let len = strlcpy(&mut packet[46..], signed, FUNC);
    from.reply(&packet[..46 + len as usize]);
    commands[i][0] = 0;
    *net.rcon_trying -= 1;

    // the others for this server need a new one, and more time
    if (0..RCONS).any(|k| waiting(commands, k)) {
        from.reply(GETCHALLENGE);
        for k in 0..RCONS {
            if waiting(commands, k) {
                (*net.rcon_timeouts)[k] = net.realtime() + net.rcon_secure_challengetimeout.value() as f64;
            }
        }
    }
    true
}

/// "Connect: replying to challenge...", and the rest of the connect request behind `packet`'s mark
unsafe fn send_connect(net: &Net, from: &From, build: impl FnOnce(&mut Print)) {
    net.connect_status(c"Connect: replying to challenge...");
    from.tell_userinfo();
    // longer than all its parts can be (in the C 65 KB)
    let mut packet = [0u8; 20000];
    packet[..4].copy_from_slice(&MARK);
    let mut p = Print::new(&mut packet[4..]);
    build(&mut p);
    p.finish();
    let len = 4 + until_nul(&packet[4..]).len();
    from.reply(&packet[..len]);
}

/// which of these master servers has this address
unsafe fn find_master(mut masters: impl Iterator<Item = Cvar>, port: c_int, peer: &Address) -> Option<(usize, Cvar)> {
    let mut i = 0;
    masters.find_map(|m| {
        i += 1;
        (!m.is_empty() && resolve(m.string(), port).is_some_and(|a| a.same(peer))).then_some((i - 1, m))
    })
}

/// NetConn_ClientParsePacket_ServerList_ParseDPList
unsafe fn dp_list(net: &Net, menu: &Menu, from: &From, data: &[u8], extended: bool) {
    let master = find_master(net.dpmasters(), 27950, from.peer);
    if net.net_sourceaddresscheck.integer() != 0 && master.is_none() {
        let extended = if extended { c"extended " } else { c"" };
        Con_Printf(c"^3ignoring DarkPlaces %sserver list from unrecognised master %s\n".as_ptr(), extended.as_ptr(), from.chars());
        return;
    }
    let status = menu.dpmasterstatus();
    let (i, name) = master.map_or((status.len(), from.chars()), |(i, m)| (i, m.string()));
    xrs_net_slist_dp_masterlist(menu.list, data.as_ptr(), data.len() as c_int, extended, status.as_mut_ptr(), status.len(), i, name);
}

/// NetConn_ClientParsePacket_ServerList_ParseQWList
unsafe fn qw_list(net: &Net, menu: &Menu, from: &From, data: &[u8]) {
    let master = find_master(menu.qwmasters(), 27000, from.peer);
    if net.net_sourceaddresscheck.integer() != 0 && master.is_none() {
        Con_Printf(c"^3ignoring QuakeWorld server list from unrecognised master %s\n".as_ptr(), from.chars());
        return;
    }
    let status = master.map_or(core::ptr::null_mut(), |(i, _)| &mut menu.qwmasterstatus()[i] as *mut u8);
    xrs_net_slist_qw_masterlist(menu.list, data.as_ptr(), data.len() as c_int, status, master.map_or(from.chars(), |(_, m)| m.string()));
}

/// Answers of servers and masters to our questions, which are only looked at outside of the game. True if it was one.
unsafe fn list_command(net: &Net, menu: &Menu, from: &From, command: &mut Command, data: &[u8]) -> bool {
    let list: &List = menu.list;
    let text = command.text();
    // a list may be longer than the copy with a terminator, but as in the C only as much of it counts
    let raw = |skip: usize| data.get(skip..text.len()).unwrap_or(&[]);
    if text.starts_with(b"statusResponse\n") {
        let s = command.tail(15);
        xrs_net_slist_reply(list, STATUS, from.chars(), s.as_mut_ptr(), s.len() as c_int);
    } else if text.starts_with(b"infoResponse\n") {
        let s = command.tail(13);
        xrs_net_slist_reply(list, INFO, from.chars(), s.as_mut_ptr(), s.len() as c_int);
    } else if list.full() {
        return false;
    } else if text.starts_with(b"getserversResponse\\") {
        dp_list(net, menu, from, raw(18), false);
    } else if text.starts_with(b"getserversExtResponse") {
        dp_list(net, menu, from, raw(21), true);
    } else if text.starts_with(b"d\n") {
        qw_list(net, menu, from, raw(2));
    } else {
        return false;
    }
    true
}

unsafe fn parse_command(net: &Net, data: &[u8], from: From) {
    if net.developer_networking.integer() != 0 {
        Con_Printf(c"NetConn_ClientParsePacket: %s sent us a command:\n".as_ptr(), from.chars());
        Com_HexDumpToConsole(data.as_ptr(), data.len().min(super::state::LINE - 1) as c_int);
    }
    let mut buffers = Buffers::new();
    let (socket, peer_text) = (from.socket, from.text);
    let peer: *mut Address = &mut *from.peer;
    let Some(mut command) = buffers.receive(data, socket, &*peer, |s, n, out, out_len| Crypto_ClientParsePacket(s, n, out, out_len, peer, chars(&peer_text))) else { return };
    let connecting = *net.connect_trying;
    let text = command.text();

    if let Some(challenge) = text.strip_prefix(b"challenge ") {
        if *net.rcon_trying != 0 && answer_rcon_challenge(net, &from, challenge) {
            // it is used up, so it can't be used to connect
            return;
        }
        if connecting {
            // DarkPlaces (or Quake 3)
            if net.wrong_server(from.peer, c"challenge", from.chars()) {
                return;
            }
            Con_DPrintf(c"\"%s\" received, sending connect request back to %s\n".as_ptr(), command.chars(0), from.chars());
            let mut protocols = [0u8; 1400];
            Protocol_Names(protocols.as_mut_ptr() as *mut c_char, protocols.len());
            send_connect(net, &from, |p| {
                p.put(b"connect\\protocol\\darkplaces 3\\protocols\\").put(until_nul(&protocols)).put(until_nul(&*net.connect_userinfo)).put(b"\\challenge\\").put(until_nul(challenge));
            });
            return;
        }
    }
    if text == b"accept" && connecting {
        if !net.wrong_server(from.peer, c"accept", from.chars()) {
            xrs_net_established(from.socket, from.peer, PROTOCOL_DARKPLACES3);
        }
        return;
    }
    if text.len() > 7 && text.starts_with(b"reject ") && connecting {
        if net.wrong_server(from.peer, c"reject", from.chars()) {
            return;
        }
        *net.connect_trying = false;
        let reason = until_nul(&text[7..text.len().min(7 + 127)]);
        Print::new(&mut *net.cl_connect_status).put(b"Connect: rejected, ").put(reason).finish();
        Con_Printf(c"^1Connect: rejected by %s\n^1%.*s\n".as_ptr(), from.chars(), reason.len() as c_int, command.chars(7));
        return;
    }
    if let Some(menu) = net.menu() {
        if !(menu.ingame)() && list_command(net, menu, &from, &mut command, data) {
            return;
        }
    }
    let text = command.text();
    if let Some(answer) = text.strip_prefix(b"extResponse ") {
        net.cl_extresponses.add(b"\"", from.name(), until_nul(answer));
        return;
    }
    if text.starts_with(b"ping") {
        if net.developer_extra.integer() != 0 {
            Con_DPrintf(c"Received ping from %s, sending ack\n".as_ptr(), from.chars());
        }
        from.reply(b"\xff\xff\xff\xffack");
        return;
    }
    if text.starts_with(b"ack") {
        return;
    }
    quakeworld_command(net, &from, &mut command);
}

/// QuakeWorld's commands are single characters.
unsafe fn quakeworld_command(net: &Net, from: &From, command: &mut Command) {
    let connecting = *net.connect_trying;
    match *command.text() {
        [b'c', b'-' | b'0'..=b'9', ..] if connecting => {
            // a challenge
            if net.wrong_server(from.peer, c"c", from.chars()) {
                return;
            }
            Con_DPrintf(c"challenge %s received, sending QuakeWorld connect request back to %s\n".as_ptr(), command.chars(1), from.chars());
            *net.qw_qport = net.qport.integer();
            let challenge = atoi(&command.text()[1..]);
            send_connect(net, from, |p| {
                p.put(b"connect 28 ").int(*net.qw_qport as i64, 0).put(b" ").int(challenge as i64, 0).put(b" \"");
                p.put(until_nul(&*net.userinfo)).put(until_nul(&*net.connect_userinfo)).put(b"\"\n");
            });
        }
        [b'j', ..] if connecting => {
            // accepted
            if !net.wrong_server(from.peer, c"j", from.chars()) {
                let mut peer = *from.peer;
                xrs_net_established(from.socket, &mut peer, PROTOCOL_QUAKEWORLD);
            }
        }
        [b'n', b'\\', _, ..] => {
            // a server's status
            let Some(menu) = net.menu() else { return };
            if menu.list.consoleoutput() && net.developer_networking.integer() >= 2 {
                Con_Printf(c"QW server status from server at %s:\n%s\n".as_ptr(), from.chars(), command.chars(1));
            }
            let s = command.tail(1);
            xrs_net_slist_reply(menu.list, QUAKEWORLD, from.chars(), s.as_mut_ptr(), s.len() as c_int);
        }
        [b'n', ..] => {
            // text to print, also a remote console's
            if net.net_sourceaddresscheck.integer() != 0 && !from.peer.same(&*net.connect_address) && !from.peer.same(&*net.rcon_address) {
                Con_Printf(c"^3ignoring n message from wrong server %s\n".as_ptr(), from.chars());
                return;
            }
            Con_Printf(c"QW print command from server at %s:\n%s\n".as_ptr(), from.chars(), command.chars(1));
        }
        _ => {}
    }
}

/// a NetQuake control message; `data` is behind the header
unsafe fn parse_control(net: &Net, data: &[u8], from: From) {
    let mut m = Received::new(net.env.cl_message, data);
    let extra = net.developer_extra.integer() != 0;
    let line = net.cl_readstring;
    match m.byte() {
        CCREP_ACCEPT => {
            if extra {
                Con_DPrintf(c"Datagram_ParseConnectionless: received CCREP_ACCEPT from %s.\n".as_ptr(), from.chars());
            }
            if *net.connect_trying && !net.wrong_server(from.peer, c"CCREP_ACCEPT", from.chars()) {
                // the game goes on at another port
                let mut game = *from.peer;
                game.set_port(m.long());
                // what ProQuake adds: whether it is one, its version, and flags
                *net.proquake_servermod = if data.len() >= 6 { m.byte() } else { 0 };
                *net.proquake_serverversion = if data.len() >= 7 { m.byte() } else { 0 };
                *net.proquake_serverflags = if data.len() >= 8 { m.byte() } else { 0 };
                if *net.proquake_servermod == 1 {
                    Con_Printf(c"Connected to ProQuake %.1f server, enabling precise aim\n".as_ptr(), (*net.proquake_serverversion as f32 / 10.0) as f64);
                }
                from.tell_userinfo();
                xrs_net_established(from.socket, &mut game, PROTOCOL_QUAKE);
            }
        }
        CCREP_REJECT => {
            if !net.wrong_server(from.peer, c"CCREP_REJECT", from.chars()) {
                *net.connect_trying = false;
                let reason = cstr(m.string(line));
                Print::new(&mut *net.cl_connect_status).put(b"Connect: rejected, ").put(reason).finish();
                Con_Printf(c"^1Connect: rejected by %s\n%s\n".as_ptr(), from.chars(), m.string(line));
            }
        }
        CCREP_SERVER_INFO => {
            if extra {
                Con_DPrintf(c"Datagram_ParseConnectionless: received CCREP_SERVER_INFO from %s.\n".as_ptr(), from.chars());
            }
            if let Some(menu) = net.menu() {
                quake_server_info(menu.list, &mut m, &from, line);
            }
        }
        CCREP_RCON => {
            if net.net_sourceaddresscheck.integer() != 0 && !from.peer.same(&*net.rcon_address) {
                Con_Printf(c"^3ignoring CCREP_RCON message from wrong server %s\n".as_ptr(), from.chars());
            } else {
                if extra {
                    Con_DPrintf(c"Datagram_ParseConnectionless: received CCREP_RCON from %s.\n".as_ptr(), from.chars());
                }
                Con_Printf(c"%s\n".as_ptr(), m.string(line));
            }
        }
        CCREP_PLAYER_INFO => Con_Printf(c"Datagram_ParseConnectionless: received CCREP_PLAYER_INFO from %s.\n".as_ptr(), from.chars()),
        CCREP_RULE_INFO => Con_Printf(c"Datagram_ParseConnectionless: received CCREP_RULE_INFO from %s.\n".as_ptr(), from.chars()),
        _ => {}
    }
    SZ_Clear(net.env.cl_message);
}

unsafe fn quake_server_info(list: &List, m: &mut Received, from: &From, line: *mut [u8; super::state::LINE]) {
    // Quake servers may tell a strange address, so the real one is kept
    m.string(line);
    let i = xrs_net_slist_process_reply(list, from.chars());
    if i < 0 {
        return;
    }
    let info = &mut (*list.entry(i as usize)).info;
    info.game_len = strlcpy(&mut info.game, b"Quake", FUNC);
    info.mod_len = strlcpy(&mut info.mod_, b"", FUNC);
    info.name_len = strlcpy(&mut info.name, cstr(m.string(line)), FUNC);
    info.map_len = strlcpy(&mut info.map, cstr(m.string(line)), FUNC);
    info.numplayers = m.byte();
    info.maxplayers = m.byte();
    info.protocol = m.byte();
    xrs_net_slist_update_cache(list, i);
}

/// the length of a NetQuake control message, if it is one of this length
pub fn is_control(data: &[u8]) -> bool {
    data.len() >= 5 && data.first_chunk().is_some_and(|&h| u32::from_be_bytes(h) == super::channel::FLAG_CTL | data.len() as u32)
}

/// NetConn_ClientParsePacket: 1 if it was a command or control packet, otherwise what the connection made of it
/// (`xrs_net_receive`; a complete message is parsed here). For a QuakeWorld server that is 0 then.
///
/// # Safety
/// `data` has `length` bytes, `socket` is open. The engine may leave by longjmp (Host_Error) out of this.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_client_packet(socket: *mut Socket, data: *const u8, length: c_int, peer: *mut Address) -> c_int {
    let net = net();
    let data = core::slice::from_raw_parts(data, length.max(0) as usize);
    let command = data.starts_with(&MARK) && data.len() >= 5;
    // the packets of the game first, they are the most
    if !command {
        let conn = net.env.client();
        let ours = !conn.is_null() && (*conn).mysocket == socket as *mut _ && (*conn).peeraddress.same(&*peer);
        let receive = || xrs_net_receive(&mut *conn, data.as_ptr(), data.len(), *net.cls_protocol, net.net_messagetimeout.value() as f64, net.env);
        if ours && *net.cls_protocol == PROTOCOL_QUAKEWORLD && data.len() >= 8 {
            match receive() {
                2 => {
                    CL_ParseServerMessage();
                    return 0;
                }
                // The C goes on here: such a packet may still be a control message, and is given to the connection again.
                _ => {}
            }
        }
        if !(is_control(data) && !net.encryption_required()) {
            if !ours || data.len() < 8 {
                return 0;
            }
            let ret = receive();
            if ret == 2 {
                CL_ParseServerMessage();
            }
            return ret;
        }
    }
    other_packet(net, socket, data, &mut *peer, command);
    1
}

/// (not inlined: its large buffers are on the stack)
#[inline(never)]
unsafe fn other_packet(net: &Net, socket: *mut Socket, data: &[u8], peer: &mut Address, command: bool) {
    let text = address_text(peer);
    let from = From { socket, peer, text };
    if command {
        parse_command(net, &data[4..], from);
    } else {
        parse_control(net, &data[4..], from);
    }
}

/// Another try to connect, once per second. False if that was the last one.
unsafe fn connect_retry(net: &Net) -> bool {
    let peer = &*net.connect_address;
    let tries = &mut *net.connect_remainingtries;
    if *tries <= 0 {
        *net.connect_trying = false;
        net.connect_status(c"Connect: failed, no reply");
        Con_Printf(c"^1%s from %s\n".as_ptr(), net.cl_connect_status, chars(&address_text(peer)));
        return false;
    }
    *tries -= 1;
    let word: &[u8] = if *tries == 1 { b" retry left..." } else { b" retries left..." };
    Print::new(&mut *net.cl_connect_status).put(b"Connect: sending initial request, ").int(*tries as i64, 0).put(word).finish();
    *net.connect_nextsendtime = net.realtime() + 1.0;

    let socket = *net.connect_socket;
    write_bytes(socket, GETCHALLENGE, peer);
    // We say we are ProQuake (1) 3.40 (34, with its flags and password zero), the first with the NAT fix, or its
    // servers wouldn't use it.
    Control::new(net.env.cl_message, CCREQ_CONNECT).string(c"QUAKE".as_ptr()).bytes([PROTOCOL_VERSION, 1, 34, 0]).long(0).send(socket, peer);
    true
}

/// NetConn_ClientFrame behind NetConn_UpdateSockets
///
/// # Safety
/// Called by the engine's main thread. The engine may leave by longjmp (Host_Error) out of this.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_client_frame() {
    let net = net();
    if *net.connect_trying && *net.connect_nextsendtime < net.realtime() && !connect_retry(net) {
        return;
    }
    let mut packet = MaybeUninit::<[u8; PACKET]>::uninit();
    let mut peer = Address { kind: 0, port: 0, storage: [0; 256] };
    let mut i = 0;
    // (asked again for each packet: one can make the engine close the sockets)
    while net.cl_sockets.get(i).is_some() {
        while let Some(socket) = net.cl_sockets.get(i).filter(|s| !s.is_null()) {
            let length = xrs_net_read(socket, packet.as_mut_ptr() as *mut u8, PACKET as c_int, &mut peer);
            if length <= 0 {
                break;
            }
            xrs_net_client_packet(socket, packet.as_ptr() as *const u8, length, &mut peer);
        }
        i += 1;
    }
    xrs_net_query_frame();
    let conn = net.env.client();
    if !conn.is_null() && net.realtime() > (*conn).timeout && !*net.sv_active {
        CL_DisconnectEx(true, c"Connection timed out".as_ptr());
    }
}
