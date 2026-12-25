// Copyright (C) 2010-2015 Rudolf Polzer (divVerent)
// Copyright (C) 2010-2020 Ashley Rose Hale (LadyHavoc)
// Copyright (C) 2010-2026 DarkPlaces contributors
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/crypto.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The client's side of the handshake: it answers the server's challenge and messages 1, 3 and 5. It also reads the
//! keys of servers in their info replies, and refuses to connect without encryption or a known key where one of
//! the two is required.

use super::engine::*;
use super::handshake::*;
use super::hostkeys;
use crate::netchan::address::Address;
use crate::netchan::channel::{Crypto, FLAG_CTL};
use crate::netchan::text::{atoi, cstr, strlcpy, until_nul, Print};
use core::ffi::{c_char, c_int, CStr};
use core::sync::atomic::{AtomicI32, Ordering};

// CCREP_*, which need no authentication
const SERVER_INFO: u8 = 0x83;
const PLAYER_INFO: u8 = 0x84;
const RULE_INFO: u8 = 0x85;

/// extensions behind a challenge (FTEQW's)
const VLEN: &[u8; 4] = b"vlen";
const D0PK: &[u8; 4] = b"d0pk";

const KEY_KNOWN: &CStr = c"Server tried an unauthenticated connection even though a host key is present";
const NOT_REQUIRED: &CStr = c"This server requires encryption to be not required (crypto_aeslevel <= 2)";

/// Crypto_ClientError: the engine sees a reject of the server in place of the packet
fn reject(out: &mut Output, text: &CStr) -> c_int {
    out.reject(text);
    REPLACE
}

/// ends the handshake because of an error
unsafe fn fail(crypto: *mut Crypto, out: &mut Output, text: &CStr) -> c_int {
    xrs_crypto_clear(crypto);
    reject(out, text)
}

/// The server wants to go on without authentication: only if we don't know better, and don't need encryption.
unsafe fn plain(key: Option<&hostkeys::HostKey>, key_known: &CStr, encryption: bool, out: &mut Output) -> c_int {
    if key.is_some() {
        reject(out, key_known)
    } else if encryption {
        reject(out, NOT_REQUIRED)
    } else {
        NOMATCH
    }
}

/// Whether the packet is not from the server we connect to. Says so to developers.
unsafe fn wrong_server(what: &[u8], peer: &Address, from: *const c_char, out: &mut Output) -> bool {
    let g = globals();
    if g.net_sourceaddresscheck.integer() == 0 || peer.same(&*g.connect_address) {
        return false;
    }
    let mut text = [0; 128];
    Print::new(&mut text).put(b"ignoring ").put(what).put(b" message from wrong server ").put(cstr(from)).finish();
    out.nothing(&text);
    true
}

/// the extension d0pk behind a challenge: which keys the server knows
fn known_keys(mut data: &[u8]) -> Option<&[u8]> {
    let mut found = None;
    while let Some((head, rest)) = data.split_first_chunk::<8>() {
        data = rest;
        let len = u32::from_le_bytes(head[4..].try_into().unwrap()) as usize;
        if head[..4] == VLEN[..] && data.len() >= 4 && data.len() - 4 >= len {
            if data[..4] == D0PK[..] {
                found = Some(&data[4..4 + len]);
            }
            data = &data[4 + len..];
        }
    }
    found
}

/// "challenge ": the answer is message 0, if we and the server have a key in common
unsafe fn challenge(crypto: *mut Crypto, packet: &[u8], out: &mut Output) -> c_int {
    static NUMBER: AtomicI32 = AtomicI32::new(0);
    let g = globals();
    let known = hostkeys::find(&*g.connect_address);
    let want_key = known.map(|k| k.key as usize);
    let c = &mut *crypto;
    let required = g.level() >= 3;
    // If we leave now, the connection isn't authenticated.
    c.authenticated = false;

    let mut data = Some(packet);
    let text = take_text(&mut data).map_or(&b""[..], |t| &t[10..]);
    let Some(extensions) = data else { return plain(known, KEY_KNOWN, required, out) };
    let Some(keys) = known_keys(extensions) else {
        return plain(known, c"Server tried an unauthenticated connection even though authentication is required", required, out);
    };

    // First the keys the server has an ID for, then an empty text, then others it accepts. The last one that we know
    // counts. For the client it can be of both lists, if there is none in the first one.
    let mut keys = Some(keys);
    let mut server_can = true;
    let (mut client_key, mut server_key) = (None, None);
    while let Some(p) = take_text(&mut keys) {
        if p.is_empty() {
            if !server_can || client_key.is_some() {
                break;
            }
            server_can = false;
            continue;
        }
        for i in g.keys_with(p) {
            if g.has_id(i) {
                client_key = Some(i);
            }
            if server_can && want_key.is_none_or(|w| w == i) {
                server_key = Some(i);
            }
        }
    }

    if known.is_some() && server_key.is_none() {
        return reject(out, c"Server CA does not match stored host key, refusing to connect");
    }
    let Some(first_key) = server_key.or(client_key) else { return plain(None, KEY_KNOWN, required, out) };

    let h = handshake(crypto);
    h.cdata_id = NUMBER.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    h.server_key = server_key.map_or(-1, |i| i as c_int);
    h.client_key = client_key.map_or(-1, |i| i as c_int);
    c.dhkey = [0; DHKEY];
    strlcpy(&mut h.challenge, text, c"Crypto_ClientParsePacket");
    for text in [&mut c.client_keyfp, &mut c.client_idfp, &mut c.server_keyfp, &mut c.server_idfp] {
        text[0] = 0;
    }
    h.wantserver_idfp = known.map_or([0; 45], |k| k.idfp);
    h.wantserver_issigned = known.is_some_and(|k| k.issigned);
    if let Some(known) = known.filter(|k| k.idfp[0] != 0) {
        // we know what to expect of the server
        h.wantserver_aes = match g.level().clamp(0, 3) {
            0 if known.aeslevel >= 3 => return reject(out, NOT_REQUIRED),
            3 if known.aeslevel <= 0 => return reject(out, c"This server requires encryption to be supported (crypto_aeslevel >= 1, and d0_rijndael library must be present)"),
            level => known.aeslevel + level >= 3,
        };
    }

    let mut line = [0; 1024];
    Print::new(&mut line).put(b"d0pk\\cnt\\0\\id\\").int(h.cdata_id as i64, 0).put(b"\\aeslevel\\").int(g.level() as i64, 0).put(b"\\challenge\\").put(text).finish();
    out.text(until_nul(&line));
    for key in [server_key, client_key] {
        out.text(key.map_or(b"", |i| until_nul(g.fingerprint(i))));
    }

    if let Some(key) = client_key {
        strlcpy(&mut c.client_keyfp, until_nul(g.fingerprint(key)), c"Crypto_ClientParsePacket");
        strlcpy(&mut c.client_idfp, until_nul(g.id_fingerprint(key)), c"Crypto_ClientParsePacket");
        c.client_issigned = g.id_is_signed(key);
    }
    if let Err(text) = h.use_key(first_key as c_int) {
        return fail(crypto, out, text);
    }
    if server_key.is_some() {
        h.next_step = 1;
        return out.finish_text();
    }
    // the server doesn't prove its ID, so ours comes at once
    if !out.library(|p, n| xrs_d0_start(h.id, p, n)) {
        return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_start failed");
    }
    h.next_step = 5;
    out.finish()
}

/// Whether the connection will be encrypted, which the server decided; the message if that is not possible or allowed.
unsafe fn encryption(h: &Handshake, message: &Message) -> Result<bool, &'static CStr> {
    let aes = message.value("aes").map_or(0, atoi) != 0;
    let level = globals().level();
    if h.wantserver_idfp[0] != 0 && !aes && h.wantserver_aes {
        Err(c"Stored host key requires encryption, but server did not enable encryption")
    } else if aes && level <= 0 {
        Err(c"Server insists on encryption too hard")
    } else if !aes && level >= 3 {
        Err(c"Server insists on plaintext too hard")
    } else {
        Ok(aes)
    }
}

/// Message 1: the server starts to prove its ID.
unsafe fn ask(crypto: *mut Crypto, h: &mut Handshake, message: &Message, out: &mut Output) -> c_int {
    (*crypto).use_aes = match encryption(h, message) {
        Ok(aes) => aes,
        Err(text) => return fail(crypto, out, text),
    };
    out.message(2, h.cdata_id, None);
    let (data, len) = parts(message.data);
    if !out.library(|p, n| xrs_d0_challenge(h.id, data, len, p, n)) {
        return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_challenge failed");
    }
    h.next_step = 3;
    out.finish()
}

/// Message 3: the proof of the server's ID. If we have one too, it's our turn.
unsafe fn check(crypto: *mut Crypto, h: &mut Handshake, message: &Message, out: &mut Output) -> c_int {
    let g = globals();
    let c = &mut *crypto;
    let Some(issigned) = h.verify(message.data) else {
        return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_verify failed (server authentication error)");
    };
    let key = g.fingerprint(h.server_key as usize);
    strlcpy(&mut c.server_keyfp, until_nul(key), c"Crypto_ClientParsePacket");
    if !issigned && h.wantserver_issigned {
        return fail(crypto, out, c"Stored host key requires a valid signature, but server did not provide any");
    }
    c.server_issigned = issigned;
    c.server_idfp = [0; 45];
    let Some(id) = h.other_fingerprint() else { return fail(crypto, out, c"d0_blind_id_fingerprint64_public_id failed") };
    c.server_idfp = id;
    if h.wantserver_idfp[0] != 0 && h.wantserver_idfp != id {
        return fail(crypto, out, c"Server ID does not match stored host key, refusing to connect");
    }
    let Some(session) = h.session_key() else { return fail(crypto, out, c"d0_blind_id_sessionkey_public_id failed") };
    c.dhkey = session;

    let mut line = [0; 128];
    Print::new(&mut line).put(if c.use_aes { b"1 " } else { b"0 " }).put(until_nul(&id)).put(if issigned { b"@" } else { b"@~" }).put(until_nul(key)).finish();
    hostkeys::store(&*g.connect_address, &line, false);

    if h.client_key < 0 {
        // that was all
        c.authenticated = true;
        h.next_step = 0;
        out.challenge();
        return REPLACE;
    }
    out.message(4, h.cdata_id, None);
    if h.use_key(h.client_key).is_err() {
        return fail(crypto, out, c"d0_blind_id_copy failed");
    }
    if !out.library(|p, n| xrs_d0_start(h.id, p, n)) {
        return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_start failed");
    }
    h.next_step = 5;
    out.finish()
}

/// Message 5: the server asks for the proof of our ID.
unsafe fn prove(crypto: *mut Crypto, h: &mut Handshake, message: &Message, out: &mut Output) -> c_int {
    let c = &mut *crypto;
    if h.server_key < 0 {
        // there was no message 1
        c.use_aes = match encryption(h, message) {
            Ok(aes) => aes,
            Err(text) => return fail(crypto, out, text),
        };
    }
    out.message(6, h.cdata_id, None);
    let (data, len) = parts(message.data);
    if !out.library(|p, n| xrs_d0_response(h.id, data, len, p, n)) {
        return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_response failed");
    }
    let Some(key) = h.session_key() else { return fail(crypto, out, c"d0_blind_id_sessionkey_public_id failed") };
    mix(&mut c.dhkey, &key);
    c.authenticated = true;
    h.next_step = 0;
    out.finish()
}

unsafe fn parse(packet: &[u8], peer: &Address, from: *const c_char, out: &mut Output) -> c_int {
    let g = globals();
    if !xrs_crypto_available() {
        return NOMATCH;
    }
    let crypto = g.client;
    let trying = *g.connect_trying;
    let accept = trying && packet == b"accept";
    if (accept || (trying && packet.first() == Some(&b'j'))) && can_encrypt() {
        // (we also get here when the connection is an authenticated one)
        if accept && (*crypto).authenticated {
            return NOMATCH;
        }
        return plain(hostkeys::find(&*g.connect_address), KEY_KNOWN, g.aeslevel.integer() >= 3, out);
    }
    if packet.len() >= 5 && packet[..4] == (FLAG_CTL | packet.len() as u32).to_le_bytes() {
        if matches!(packet[4], SERVER_INFO | PLAYER_INFO | RULE_INFO) {
            return NOMATCH;
        }
        return plain(hostkeys::find(&*g.connect_address), KEY_KNOWN, g.aeslevel.integer() >= 3, out);
    }
    if let Some(info) = packet.strip_prefix(b"infoResponse\n") {
        if let Some(keys) = info_value(info, "d0_blind_id") {
            hostkeys::store(peer, keys, true);
        }
        return NOMATCH;
    }
    if let Some(info) = packet.strip_prefix(b"statusResponse\n") {
        // only the first line, and as in the C what is behind it if that ends in the middle of a pair
        let mut info = info.to_vec();
        if let Some(end) = info.iter().position(|&c| c == b'\n' || c == 0) {
            info[end] = 0;
        }
        if let Some(keys) = info_value(&info, "d0_blind_id") {
            hostkeys::store(peer, keys, true);
        }
        return NOMATCH;
    }
    if !trying {
        return NOMATCH;
    }
    if packet.len() > 10 && packet.starts_with(b"challenge ") {
        if wrong_server(b"challenge", peer, from, out) {
            return DISCARD;
        }
        return challenge(crypto, packet, out);
    }

    let Some(message) = Message::new(packet) else { return NOMATCH };
    if wrong_server(b"d0pk\\", peer, from, out) {
        return DISCARD;
    }
    let Some(step) = message.value("cnt") else { return reject(out, c"d0pk\\ message without cnt") };
    if message.data.is_none() {
        return reject(out, c"d0pk\\ message without attachment");
    }
    let (step, answer): (c_int, unsafe fn(*mut Crypto, &mut Handshake, &Message, &mut Output) -> c_int) = match step {
        b"1" => (1, ask),
        b"3" => (3, check),
        b"5" => (5, prove),
        _ => return out.nothing(b"Got unknown d0_blind_id message from server\0"),
    };
    // (where the C crashes because there is no handshake, this one is new and waits for no message)
    let h = handshake(crypto);
    if let Err(text) = message.check(h, step) {
        return out.nothing(&text);
    }
    // no new request for a challenge while this goes on
    *g.connect_nextsendtime = (*g.connect_nextsendtime).max(g.realtime() + 1.0);
    answer(crypto, h, &message, out)
}

/// Crypto_ClientParsePacket
///
/// # Safety
/// `data` has `len` bytes, `out` has room for `*out_len`, `from` is `peer` as text. Called by the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_client_packet(data: *const u8, len: usize, out: *mut u8, out_len: &mut usize, peer: &Address, from: *const c_char) -> c_int {
    let mut output = Output::new(core::slice::from_raw_parts_mut(out, *out_len));
    let result = parse(core::slice::from_raw_parts(data, len), peer, from, &mut output);
    if let Some(length) = output.length {
        *out_len = length;
    }
    result
}
