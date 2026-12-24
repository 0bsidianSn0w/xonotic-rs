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

//! The server's packets outside of a connection (NetConn_ServerParsePacket): challenges, connecting, what the server
//! says about itself, and the remote console. quakeserver.rs has NetQuake's versions of the same.
//!
//! Anybody can send these with a forged address, so a new client has to send back a challenge it was sent, and what
//! costs more than it does the sender is limited per address (flood.rs).

use super::address::{Address, LOOP};
use super::channel::{Crypto, NetConn};
use super::client::{is_control, PACKET};
use super::command::{Buffers, Command, MARK};
use super::engine::*;
use super::flood::xrs_net_prevent_flood;
use super::infostring::value;
use super::query::xrs_net_heartbeat;
use super::receive::xrs_net_receive;
use super::slist::chars;
use super::sockets::{write_bytes, xrs_net_read};
use super::state::{address_text, net, Client, Net, Socket, LINE};
use super::text::{cstr, until_nul, Print};
use super::{quakeserver, rcon};
use core::ffi::{c_char, c_int};
use core::mem::MaybeUninit;

/// who sent a packet, and to which of our sockets
pub struct From<'a> {
    pub socket: *mut Socket,
    pub peer: &'a mut Address,
    pub text: [u8; 128],
}

impl From<'_> {
    pub fn chars(&self) -> *const c_char {
        chars(&self.text)
    }

    pub unsafe fn reply(&self, data: &[u8]) {
        write_bytes(self.socket, data, self.peer);
    }

    /// whether they may, at this level of sv_public (a local client always may)
    pub unsafe fn allowed(&self, net: &Net, above: c_int) -> bool {
        self.peer.kind == LOOP || net.sv_public.integer() > above
    }

    /// NetConn_PreventFlood for connect requests
    pub unsafe fn connects_too_often(&self, net: &Net) -> bool {
        xrs_net_prevent_flood(self.peer, net.connectfloods, net.connectflood_count, net.net_connectfloodblockingtimeout.value() as f64, true, net.realtime())
    }

    /// NetConn_PreventFlood for questions about the server
    pub unsafe fn asks_too_often(&self, net: &Net) -> bool {
        xrs_net_prevent_flood(self.peer, net.getstatusfloods, net.getstatusflood_count, net.net_getstatusfloodblockingtimeout.value() as f64, false, net.realtime())
    }

    /// the client with this address and its connection
    pub unsafe fn known_client(&self, net: &Net) -> Option<(Client, &'static mut NetConn)> {
        net.clients().map(|(_, c)| (c, c.connection())).find(|&(_, conn)| !conn.is_null() && self.peer.same(&(*conn).peeraddress)).map(|(c, conn)| (c, &mut *conn))
    }
}

/// NetConn_BuildChallengeString: random characters that need no quoting anywhere, and a terminator
pub unsafe fn challenge_string(out: &mut [u8; 12]) {
    for c in &mut out[..11] {
        *c = loop {
            let c = (rand() % (127 - 33) + 33) as u8;
            if !matches!(c, b'\\' | b';' | b'"' | b'%' | b'/') {
                break c;
            }
        };
    }
    out[11] = 0;
}

unsafe fn getchallenge(net: &Net, from: &From, text: &[u8]) {
    let challenges = &mut *net.challenges;
    let now = net.realtime();
    let i = match challenges.iter().position(|c| c.time > 0.0 && from.peer.same(&c.address)) {
        Some(i) => {
            if challenges[i].time > now - net.net_challengefloodblockingtimeout.value() as f64 {
                return;
            }
            i
        }
        None => {
            // the oldest, or the first if all are from now
            let mut oldest = (0, now);
            for (i, c) in challenges.iter().enumerate() {
                if oldest.1 > c.time {
                    oldest = (i, c.time);
                }
            }
            challenges[oldest.0].address = *from.peer;
            challenge_string(&mut challenges[oldest.0].string);
            oldest.0
        }
    };
    challenges[i].time = now;

    let mut response = [0u8; 2800];
    response[..4].copy_from_slice(&MARK);
    let mut len = 4 + Print::new(&mut response[4..]).put(b"challenge ").put(until_nul(&challenges[i].string)).finish() as usize + 1;
    // our keys behind the terminator, if the client knows about them
    let size = response.len();
    Crypto_ServerAppendToChallenge(text.as_ptr(), text.len(), response.as_mut_ptr(), &mut len, size);
    from.reply(&response[..len]);
}

/// who is on both sides of an encrypted connection
unsafe fn print_identities(net: &Net, crypto: &Crypto, from: &From) {
    // the key is cut to what tells it apart, and marked if it isn't signed
    let or_none = |s: &'static [u8]| if s[0] != 0 { chars(s) } else { c"-".as_ptr() };
    let sign = |key: &[u8], signed: bool| if signed || key[0] == 0 { c"".as_ptr() } else { c"~".as_ptr() };
    let crypto: &'static Crypto = &*(crypto as *const Crypto);
    let len = *net.crypto_keyfp_recommended_length;
    let kind = if crypto.use_aes { c"Encrypted" } else { c"Authenticated" };
    Con_Printf(
        c"%s connection to %s is being established: client is %s@%s%.*s, I am %.*s@%s%.*s\n".as_ptr(),
        kind.as_ptr(),
        from.chars(),
        or_none(&crypto.client_idfp),
        sign(&crypto.client_keyfp, crypto.client_issigned),
        len,
        or_none(&crypto.client_keyfp),
        len,
        or_none(&crypto.server_idfp),
        sign(&crypto.server_keyfp, crypto.server_issigned),
        len,
        or_none(&crypto.server_keyfp),
    );
}

/// "connect\protocol\darkplaces 3\challenge\...", `info` is behind the first word
unsafe fn connect(net: &Net, from: &mut From, info: &[u8]) {
    let extra = net.developer_extra.integer() != 0;
    let get = |key: &[u8]| value(info, key, LINE - 1);
    // the keys of a finished handshake
    let crypto = Crypto_ServerGetInstance(from.peer);
    let crypto = if !crypto.is_null() && (*crypto).authenticated { Some(&mut *crypto) } else { None };

    if let Some(crypto) = &crypto {
        // no need to check the challenge
        if net.crypto_developer.integer() != 0 {
            print_identities(net, crypto, from);
        }
    } else {
        let challenge = get(b"challenge");
        if !challenge.is_empty() && !(*net.challenges).iter().any(|c| c.time > 0.0 && from.peer.same(&c.address) && until_nul(&c.string) == challenge) {
            return;
        }
    }

    let message = get(b"message");
    if !message.is_empty() {
        Con_DPrintf(c"Connecting client %s sent us the message: %.*s\n".as_ptr(), from.chars(), message.len() as c_int, chars(message));
    }
    let print = |text: &core::ffi::CStr| {
        if extra {
            Con_Printf(text.as_ptr(), from.chars());
        }
    };
    if !from.allowed(net, -2) {
        let reason = net.sv_public_rejectreason.string();
        if extra {
            Con_Printf(c"Datagram_ParseConnectionless: sending \"reject %s\" to %s.\n".as_ptr(), reason, from.chars());
        }
        let mut response = [0u8; 2800];
        response[..4].copy_from_slice(&MARK);
        Print::new(&mut response[4..]).put(b"reject ").put(cstr(reason)).finish();
        from.reply(until_nul(&response));
        return;
    }
    if get(b"protocol") != b"darkplaces 3" {
        print(c"Datagram_ParseConnectionless: sending \"reject Wrong game protocol.\" to %s.\n");
        from.reply(b"\xff\xff\xff\xffreject Wrong game protocol.");
        return;
    }

    // a repeated request, or somebody who comes back to the same place
    if let Some((client, conn)) = from.known_client(net) {
        if conn.crypto.authenticated {
            let Some(crypto) = &crypto else {
                print(c"Datagram_ParseConnectionless: sending \"reject Attempt to downgrade crypto.\" to %s.\n");
                from.reply(b"\xff\xff\xff\xffreject Attempt to downgrade crypto.");
                return;
            };
            let old = &conn.crypto;
            let same = |a: &[u8], b: &[u8]| until_nul(a) == until_nul(b);
            if !same(&old.client_idfp, &crypto.client_idfp) || !same(&old.server_idfp, &crypto.server_idfp) || !same(&old.client_keyfp, &crypto.client_keyfp) || !same(&old.server_keyfp, &crypto.server_keyfp) {
                print(c"Datagram_ParseConnectionless: sending \"reject Attempt to change key of crypto.\" to %s.\n");
                from.reply(b"\xff\xff\xff\xffreject Attempt to change key of crypto.");
                return;
            }
        }
        if client.begun() {
            // it crashed and comes back: it keeps what it has
            print(c"Datagram_ParseConnectionless: sending \"accept\" to %s.\n");
            from.reply(b"\xff\xff\xff\xffaccept");
            if let Some(crypto) = crypto {
                Crypto_FinishInstance(&mut conn.crypto, crypto);
            }
            SV_SendServerinfo(client.0);
        } else {
            print(c"Datagram_ParseConnectionless: sending duplicate accept to %s.\n");
            if let Some(crypto) = crypto {
                Crypto_FinishInstance(&mut conn.crypto, crypto);
            }
            from.reply(b"\xff\xff\xff\xffaccept");
        }
        return;
    }

    if from.connects_too_often(net) {
        return;
    }
    let offset = net.net_connect_entnum_ofs.integer();
    for i in 0..net.client_count() {
        let i = if offset > 0 { i.wrapping_add(offset) % net.client_count() } else { i };
        // (negative after an overflow; that is outside of the array in the C)
        if i < 0 || net.client(i).active() {
            continue;
        }
        let conn = NetConn_Open(from.socket, from.peer);
        if conn.is_null() {
            continue;
        }
        if extra {
            Con_Printf(c"Datagram_ParseConnectionless: sending \"accept\" to %s.\n".as_ptr(), chars(&(*conn).address));
        }
        from.reply(b"\xff\xff\xff\xffaccept");
        if let Some(crypto) = crypto {
            Crypto_FinishInstance(&mut (*conn).crypto, crypto);
        }
        SV_ConnectClient(i, conn);
        xrs_net_heartbeat(1);
        return;
    }
    print(c"Datagram_ParseConnectionless: sending \"reject Server is full.\" to %s.\n");
    from.reply(b"\xff\xff\xff\xffreject Server is full.");
}

/// getinfo and getstatus; `question` is behind that word: a space and a challenge, or nothing
unsafe fn tell_status(net: &Net, from: &From, question: &[u8], command: &Command, full: bool) {
    if from.asks_too_often(net) {
        return;
    }
    let challenge = if question.len() > 1 && question[0] == b' ' { command.chars(command.text().len() - question.len() + 1) } else { core::ptr::null() };
    let mut response = [0u8; 2800];
    if xrs_net_build_status(challenge, response.as_mut_ptr(), response.len(), full) {
        if net.developer_extra.integer() != 0 {
            let format = if full { c"Sending reply to client %s - %s\n" } else { c"Sending reply to master %s - %s\n" };
            Con_DPrintf(format.as_ptr(), from.chars(), chars(&response));
        }
        from.reply(until_nul(&response));
    }
}

unsafe fn parse_command(net: &Net, data: &[u8], mut from: From) {
    if net.developer_extra.integer() != 0 {
        Con_Printf(c"NetConn_ServerParsePacket: %s sent us a command:\n".as_ptr(), from.chars());
        Com_HexDumpToConsole(data.as_ptr(), data.len().min(LINE - 1) as c_int);
    }
    let mut buffers = Buffers::new();
    let peer: *mut Address = &mut *from.peer;
    let Some(command) = buffers.receive(data, from.socket, &*peer, |s, n, out, out_len| Crypto_ServerParsePacket(s, n, out, out_len, peer)) else { return };
    let text = command.text();

    if text.starts_with(b"getchallenge") && from.allowed(net, -3) {
        getchallenge(net, &from, text);
    } else if text.len() > 8 && text.starts_with(b"connect\\") {
        connect(net, &mut from, &text[7..]);
    } else if text.starts_with(b"getinfo") && from.allowed(net, -1) {
        tell_status(net, &from, &text[7..], &command, false);
    } else if text.starts_with(b"getstatus") && from.allowed(net, -1) {
        tell_status(net, &from, &text[9..], &command, true);
    } else if text.len() >= 37 && text.starts_with(b"srcon HMAC-MD4 TIME ") {
        if net.rcon_secure.integer() <= 1 {
            rcon::signed(net, &mut from, &command, 20, rcon::TIME);
        }
    } else if text.len() >= 42 && text.starts_with(b"srcon HMAC-MD4 CHALLENGE ") {
        rcon::signed(net, &mut from, &command, 25, rcon::CHALLENGE);
    } else if text.starts_with(b"rcon ") {
        if net.rcon_secure.integer() <= 0 {
            rcon::plain(net, &mut from, &command);
        }
    } else if let Some(answer) = text.strip_prefix(b"extResponse ") {
        net.sv_extresponses.add(b"'", until_nul(&from.text), until_nul(answer));
    } else if text.starts_with(b"ping") {
        if net.developer_extra.integer() != 0 {
            Con_DPrintf(c"Received ping from %s, sending ack\n".as_ptr(), from.chars());
        }
        from.reply(b"\xff\xff\xff\xffack");
    }
}

/// NetConn_ServerParsePacket: 1 if it was a command or control packet, 2 if it was a message of a client (which is
/// parsed here), otherwise 0
///
/// # Safety
/// `data` has `length` bytes, `socket` is open. The engine may leave by longjmp (Host_Error) out of this.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_server_packet(socket: *mut Socket, data: *const u8, length: c_int, peer: *mut Address) -> c_int {
    let net = net();
    if !*net.sv_active {
        return 0;
    }
    let data = core::slice::from_raw_parts(data, length.max(0) as usize);
    // Which client it is from. The remote console also needs it, its replies are reliable messages then.
    let sender = net.clients().map(|(_, c)| c).find(|c| {
        let conn = c.connection();
        !conn.is_null() && (*conn).mysocket == socket as *mut _ && (*conn).peeraddress.same(&*peer)
    });
    *net.host_client = sender.map_or(core::ptr::null_mut(), |c| c.0);

    let command = data.starts_with(&MARK) && data.len() >= 5;
    if command || (is_control(data) && data.len() <= 0xffff && quakeserver::enabled(net)) {
        other_packet(net, socket, data, &mut *peer, command);
        return 1;
    }
    let Some(client) = sender else { return 0 };
    let timeout = if client.begun() { net.net_messagetimeout } else { net.net_connecttimeout };
    if xrs_net_receive(&mut *client.connection(), data.as_ptr(), data.len(), *net.sv_protocol, timeout.value() as f64, net.env) == 2 {
        SV_ReadClientMessage();
        return 2;
    }
    0
}

/// (not inlined: its large buffers are on the stack)
#[inline(never)]
unsafe fn other_packet(net: &Net, socket: *mut Socket, data: &[u8], peer: &mut Address, command: bool) {
    let text = address_text(peer);
    let from = From { socket, peer, text };
    if command {
        parse_command(net, &data[4..], from);
    } else {
        quakeserver::parse(net, &data[4..], from);
    }
}

/// NetConn_ServerFrame
///
/// # Safety
/// Called by the thread that runs the server. The engine may leave by longjmp (Host_Error) out of this.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_server_frame() {
    let net = net();
    let mut packet = MaybeUninit::<[u8; PACKET]>::uninit();
    let mut peer = Address { kind: 0, port: 0, storage: [0; 256] };
    let mut i = 0;
    // (asked again for each packet: one can make the engine close the sockets)
    while net.sv_sockets.get(i).is_some() {
        while let Some(socket) = net.sv_sockets.get(i).filter(|s| !s.is_null()) {
            let length = xrs_net_read(socket, packet.as_mut_ptr() as *mut u8, PACKET as c_int, &mut peer);
            if length <= 0 {
                break;
            }
            xrs_net_server_packet(socket, packet.as_ptr() as *const u8, length, &mut peer);
        }
        i += 1;
    }
}
