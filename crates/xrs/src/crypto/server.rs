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

//! The server's side of the handshake: it answers messages 0, 2, 4 and 6.
//!
//! There is only one handshake at a time. The C has a table for 16 clients, but looks for the first entry whose
//! address differs from the client's, and never stores an address there: it always uses the first one.

use super::engine::*;
use super::handshake::*;
use crate::netchan::address::{Address, LOOP};
use crate::netchan::channel::Crypto;
use crate::netchan::state::Cvar;
use crate::netchan::text::{atoi, strlcpy, until_nul};
use core::cell::UnsafeCell;
use core::ffi::{c_int, CStr};

struct Server {
    crypto: Crypto,
    /// seconds of CPU time that may be used for handshakes (crypto_servercpu_accumulator)
    time_left: f64,
    /// when that was last updated
    updated: f64,
}

struct Global(UnsafeCell<Server>);

// SAFETY: only the server's thread, or the main thread with its lock, gets here, as in the C
unsafe impl Sync for Global {}

const NO_CRYPTO: Crypto = Crypto {
    dhkey: [0; DHKEY], client_idfp: [0; 45], client_keyfp: [0; 45], client_issigned: false, server_idfp: [0; 45], server_keyfp: [0; 45],
    server_issigned: false, authenticated: false, use_aes: false, data: core::ptr::null_mut(),
};

static SERVER: Global = Global(UnsafeCell::new(Server { crypto: NO_CRYPTO, time_left: 0.0, updated: 0.0 }));

/// Crypto_ServerGetInstance: the client's handshake, going on or finished; null if there is none
///
/// # Safety
/// Called with the server's lock.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_server_instance() -> *mut Crypto {
    let crypto = &raw mut (*SERVER.0.get()).crypto;
    if xrs_crypto_available() && !(*crypto).data.is_null() { crypto } else { core::ptr::null_mut() }
}

/// Forgets the server's handshake (Crypto_Shutdown).
///
/// # Safety
/// The library is still loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_server_shutdown() {
    let crypto = &raw mut (*SERVER.0.get()).crypto;
    xrs_crypto_clear(crypto);
    *crypto = NO_CRYPTO;
}

/// Crypto_FinishInstance: moves the keys of a finished handshake to `out`
///
/// # Safety
/// `crypto` is null or valid, `out` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_finish(out: *mut Crypto, crypto: *mut Crypto) -> bool {
    if crypto.is_null() || !(*crypto).authenticated {
        Con_Printf(c"Passed an invalid crypto connect instance\n".as_ptr());
        *out = NO_CRYPTO;
        return false;
    }
    xrs_crypto_clear(crypto);
    *out = core::ptr::replace(crypto, NO_CRYPTO);
    true
}

/// Crypto_ServerAppendToChallenge: tells the client which keys there are. (The result is false in any case.)
///
/// # Safety
/// `out` has `size` bytes, of which `length` are used.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_append_to_challenge(out: *mut u8, length: &mut usize, size: usize) -> bool {
    if xrs_crypto_available() {
        let more = globals().challenge_append();
        if size > *length + more.len() {
            core::ptr::copy_nonoverlapping(more.as_ptr(), out.add(*length), more.len());
            *length += more.len();
        }
    }
    false
}

/// Crypto_ServerError: tells the client that it can't connect
unsafe fn reject(out: &mut Output, message: &CStr, for_client: &CStr) -> c_int {
    Con_DPrintf(c"rejecting client: %s\n".as_ptr(), message.as_ptr());
    out.reject(for_client);
    DISCARD
}

/// ends the handshake because something in here failed
unsafe fn fail(crypto: *mut Crypto, out: &mut Output, message: &CStr) -> c_int {
    xrs_crypto_clear(crypto);
    reject(out, message, c"Internal error")
}

/// whether we sent this challenge to this address
unsafe fn challenged(peer: &Address, challenge: &[u8]) -> bool {
    (*globals().challenges).iter().any(|c| c.time > 0.0 && peer.same(&c.address) && until_nul(&c.string) == challenge)
}

/// Message 0: the keys the client wants to use, after the texts of the keys maybe already the start of its proof.
unsafe fn start(crypto: *mut Crypto, message: &mut Message, peer: &Address, out: &mut Output) -> c_int {
    let g = globals();
    let Some(challenge) = message.value("challenge") else { return out.nothing(b"missing challenge in d0pk\\0\0") };
    if !challenged(peer, challenge) {
        return out.nothing(b"invalid challenge in d0pk\\0\0");
    }

    let wanted = message.value("aeslevel").map_or(0, atoi).clamp(0, 3);
    let use_aes = match g.level().clamp(0, 3) {
        0 if wanted >= 3 => {
            let text = c"This server requires encryption to be not required (crypto_aeslevel <= 2)";
            return reject(out, text, text);
        }
        3 if wanted <= 0 => {
            let text = c"This server requires encryption to be supported (crypto_aeslevel >= 1, and d0_rijndael library must be present)";
            return reject(out, text, text);
        }
        level => wanted + level >= 3,
    };

    // the key with the highest number counts
    let mut server_key = None;
    let mut client_key = None;
    if let Some(p) = take_text(&mut message.data).filter(|p| !p.is_empty()) {
        server_key = g.keys_with(p).rfind(|&i| g.has_id(i));
        if server_key.is_none() {
            return reject(out, c"Invalid server key", c"Invalid server key");
        }
    }
    if let Some(p) = take_text(&mut message.data).filter(|p| !p.is_empty()) {
        client_key = g.keys_with(p).next_back();
        if client_key.is_none() {
            return reject(out, c"Invalid client key", c"Invalid client key");
        }
    }

    let h = handshake(crypto);
    let c = &mut *crypto;
    h.cdata_id = message.id();
    h.server_key = server_key.map_or(-1, |i| i as c_int);
    h.client_key = client_key.map_or(-1, |i| i as c_int);
    h.challenge[0] = 0;
    c.dhkey = [0; DHKEY];
    for text in [&mut c.client_keyfp, &mut c.client_idfp, &mut c.server_keyfp, &mut c.server_idfp] {
        text[0] = 0;
    }
    c.use_aes = use_aes;

    if let Some(key) = server_key {
        // we prove who we are first
        strlcpy(&mut c.server_keyfp, until_nul(g.fingerprint(key)), c"Crypto_ServerParsePacket_Internal");
        strlcpy(&mut c.server_idfp, until_nul(g.id_fingerprint(key)), c"Crypto_ServerParsePacket_Internal");
        c.server_issigned = g.id_is_signed(key);
        if let Err(text) = h.use_key(h.server_key) {
            return fail(crypto, out, text);
        }
        out.message(1, h.cdata_id, Some(use_aes));
        if !out.library(|p, n| xrs_d0_start(h.id, p, n)) {
            return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_start failed");
        }
        h.next_step = 2;
    } else if client_key.is_some() {
        if let Err(text) = h.use_key(h.client_key) {
            return fail(crypto, out, text);
        }
        out.message(5, h.cdata_id, Some(use_aes));
        let (data, len) = parts(message.data);
        if !out.library(|p, n| xrs_d0_challenge(h.id, data, len, p, n)) {
            return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_challenge failed");
        }
        h.next_step = 6;
    } else {
        xrs_crypto_clear(crypto);
        return reject(out, c"Missing client and server key", c"Missing client and server key");
    }
    out.finish()
}

/// Message 2: the client asks for the proof of our ID.
unsafe fn prove(crypto: *mut Crypto, h: &mut Handshake, message: &Message, out: &mut Output) -> c_int {
    out.message(3, h.cdata_id, None);
    let (data, len) = parts(message.data);
    if !out.library(|p, n| xrs_d0_response(h.id, data, len, p, n)) {
        return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_response failed");
    }
    let Some(key) = h.session_key() else { return fail(crypto, out, c"d0_blind_id_sessionkey_public_id failed") };
    (*crypto).dhkey = key;
    if h.client_key >= 0 {
        if h.use_key(h.client_key).is_err() {
            return fail(crypto, out, c"d0_blind_id_copy failed");
        }
        h.next_step = 4;
    } else {
        // that was all
        (*crypto).authenticated = true;
        h.next_step = 0;
    }
    out.finish()
}

/// Message 4: the client starts to prove its ID.
unsafe fn ask(crypto: *mut Crypto, h: &mut Handshake, message: &Message, out: &mut Output) -> c_int {
    out.message(5, h.cdata_id, None);
    let (data, len) = parts(message.data);
    if !out.library(|p, n| xrs_d0_challenge(h.id, data, len, p, n)) {
        return fail(crypto, out, c"d0_blind_id_authenticate_with_private_id_challenge failed");
    }
    h.next_step = 6;
    out.finish()
}

/// Message 6: the proof of the client's ID.
unsafe fn check(crypto: *mut Crypto, h: &mut Handshake, message: &Message, out: &mut Output) -> c_int {
    let c = &mut *crypto;
    let Some(issigned) = h.verify(message.data) else {
        xrs_crypto_clear(crypto);
        return reject(out, c"d0_blind_id_authenticate_with_private_id_verify failed (authentication error)", c"Authentication error");
    };
    strlcpy(&mut c.client_keyfp, until_nul(globals().fingerprint(h.client_key as usize)), c"Crypto_ServerParsePacket_Internal");
    c.client_issigned = issigned;
    c.client_idfp = [0; 45];
    let Some(id) = h.other_fingerprint() else { return fail(crypto, out, c"d0_blind_id_fingerprint64_public_id failed") };
    c.client_idfp = id;
    let Some(key) = h.session_key() else { return fail(crypto, out, c"d0_blind_id_sessionkey_public_id failed") };
    mix(&mut c.dhkey, &key);
    c.authenticated = true;
    h.next_step = 0;
    out.challenge();
    MATCH
}

/// Crypto_ServerParsePacket_Internal
unsafe fn parse(packet: &[u8], peer: &Address, out: &mut Output) -> c_int {
    let g = globals();
    if !xrs_crypto_available() {
        return NOMATCH;
    }
    let crypto = &raw mut (*SERVER.0.get()).crypto;
    if packet.len() > 8 && packet.starts_with(b"connect\\") && can_encrypt() && g.aeslevel.integer() >= 3 {
        // The challenge is checked here too, so that nobody can make us send rejects to others.
        // (Meant to be. The original looks for it in "ect\\protocol...", which doesn't start with a backslash and so has
        // no values: it always ends here, and a client without encryption gets in with crypto_aeslevel 3 too.)
        let Some(challenge) = info_value(&packet[4..], "challenge") else { return NOMATCH };
        if !challenged(peer, challenge) {
            return out.nothing(b"missing challenge in connect\0");
        }
        if (*crypto).data.is_null() || !(*crypto).authenticated {
            let text = c"This server requires authentication and encryption to be supported by your client";
            return reject(out, text, text);
        }
        return NOMATCH;
    }

    let Some(mut message) = Message::new(packet).filter(|_| peer.kind == LOOP || g.sv_public.integer() > -3) else { return NOMATCH };
    let Some(step) = message.value("cnt") else { return out.nothing(b"missing cnt in d0pk\0") };
    if message.data.is_none() {
        return out.nothing(b"missing appended data in d0pk\0");
    }
    let (step, answer): (c_int, unsafe fn(*mut Crypto, &mut Handshake, &Message, &mut Output) -> c_int) = match step {
        b"0" => return start(crypto, &mut message, peer, out),
        b"2" => (2, prove),
        b"4" => (4, ask),
        b"6" => (6, check),
        _ => return NOMATCH,
    };
    if (*crypto).data.is_null() {
        return NOMATCH;
    }
    let h = handshake(crypto);
    match message.check(h, step) {
        Ok(()) => answer(crypto, h, &message, out),
        Err(text) => out.nothing(&text),
    }
}

/// Crypto_ServerParsePacket: `parse`, but new handshakes are ignored when too much time was spent on them
/// (crypto_servercpupercent, crypto_servercpumaxtime).
///
/// # Safety
/// `data` has `len` bytes, `out` has room for `*out_len`. Called with the server's lock.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_server_packet(data: *const u8, len: usize, out: *mut u8, out_len: &mut usize, peer: &Address) -> c_int {
    let g = globals();
    let packet = core::slice::from_raw_parts(data, len);
    let limit = |v: Cvar| v.value() as f64;
    let (percent, max) = (limit(g.servercpupercent), limit(g.servercpumaxtime));
    let message = if percent > 0.0 || max > 0.0 { Message::new(packet) } else { None };

    let mut started = 0.0;
    if let Some(message) = &message {
        let server = &mut *SERVER.0.get();
        let now = g.realtime();
        if percent > 0.0 {
            server.time_left += (now - server.updated) * percent * 0.01;
            if max != 0.0 && server.time_left > max {
                server.time_left = max;
            }
        } else if max > 0.0 && now != server.updated {
            server.time_left = max;
        }
        server.updated = now;
        if server.time_left < 0.0 && message.value("cnt") == Some(b"0") {
            // (the C wanted to say this only every 5 seconds, but doesn't note when it did)
            if now > 5.0 {
                Con_Printf(c"crypto: cannot perform requested crypto operations; denial service attack or crypto_servercpupercent/crypto_servercpumaxtime are too low\n".as_ptr());
            }
            *out_len = 0;
            return DISCARD;
        }
        started = Sys_DirtyTime();
    }

    let mut output = Output::new(core::slice::from_raw_parts_mut(out, *out_len));
    let result = parse(packet, peer, &mut output);
    if let Some(length) = output.length {
        *out_len = length;
    }

    if message.is_some() {
        // the clock can be set back
        let used = (Sys_DirtyTime() - started).max(0.0);
        let left = &mut (*SERVER.0.get()).time_left;
        let debug = g.servercpudebug.integer() != 0;
        if debug {
            Con_Printf(c"crypto: accumulator was %.1f ms, used %.1f ms for crypto, ".as_ptr(), *left * 1000.0, used * 1000.0);
        }
        *left -= used;
        if debug {
            Con_Printf(c"is %.1f ms\n".as_ptr(), *left * 1000.0);
        }
    }
    result
}
