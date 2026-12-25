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

//! What client and server have in common: the state of a handshake, reading the messages and writing the answers.

use super::engine::*;
use crate::netchan::channel::Crypto;
use crate::netchan::infostring;
use crate::netchan::text::{atoi, until_nul, Print};
use core::ffi::{c_int, CStr};

// what has been done with a packet
/// nothing, it is processed as usual
pub const NOMATCH: c_int = 0;
/// it was used, and is processed as usual
pub const MATCH: c_int = 1;
/// it was used up
pub const DISCARD: c_int = 2;
/// the output is to be processed in its place
pub const REPLACE: c_int = 3;

/// crypto_data_t: a handshake that is going on (crypto_t's `data`)
pub struct Handshake {
    /// the library's side of it
    pub id: *mut BlindId,
    /// the key with which the server, and the client, proves who it is; -1: it doesn't
    pub server_key: c_int,
    pub client_key: c_int,
    /// the "cnt" of the message to come, 0: none
    pub next_step: c_int,
    /// (only for a debugger to see)
    pub challenge: [u8; 2048],
    /// the ID the server had the last time, or empty
    pub wantserver_idfp: Fingerprint,
    pub wantserver_aes: bool,
    pub wantserver_issigned: bool,
    /// number of this handshake, which all its messages have
    pub cdata_id: c_int,
}

const NEW: Handshake = Handshake { id: core::ptr::null_mut(), server_key: 0, client_key: 0, next_step: 0, challenge: [0; 2048], wantserver_idfp: [0; 45], wantserver_aes: false, wantserver_issigned: false, cdata_id: 0 };

/// The handshake of `crypto`, a new one if there is none (MAKE_CDATA). A new one waits for no message.
pub unsafe fn handshake(crypto: *mut Crypto) -> &'static mut Handshake {
    if (*crypto).data.is_null() {
        (*crypto).data = Box::into_raw(Box::new(NEW)) as *mut _;
    }
    &mut *((*crypto).data as *mut Handshake)
}

/// CLEAR_CDATA: ends the handshake of `crypto`, if there is one
///
/// # Safety
/// Nobody uses the handshake.
#[no_mangle]
pub unsafe extern "C" fn xrs_crypto_clear(crypto: *mut Crypto) {
    let data = core::mem::replace(&mut (*crypto).data, core::ptr::null_mut());
    if !data.is_null() {
        let h = Box::from_raw(data as *mut Handshake);
        if !h.id.is_null() {
            xrs_d0_free(h.id);
        }
    }
}

impl Handshake {
    /// Starts to prove or check something with key `key`; the message if it can't.
    pub unsafe fn use_key(&mut self, key: c_int) -> Result<(), &'static CStr> {
        if self.id.is_null() {
            self.id = xrs_d0_new();
        }
        if self.id.is_null() {
            return Err(c"d0_blind_id_new failed");
        }
        // (a key can be gone after crypto_reload)
        let key = globals().key(key as usize);
        if key.is_null() || xrs_d0_copy(self.id, key) == 0 {
            return Err(c"d0_blind_id_copy failed");
        }
        Ok(())
    }

    /// the key both sides have now; None if that failed
    pub unsafe fn session_key(&self) -> Option<[u8; DHKEY]> {
        let mut key = [0; DHKEY];
        let mut len = DHKEY;
        (xrs_d0_sessionkey(self.id, key.as_mut_ptr(), &mut len) != 0).then_some(key)
    }

    /// the fingerprint of the other side's ID
    pub unsafe fn other_fingerprint(&self) -> Option<Fingerprint> {
        let mut text = [0; 45];
        let mut len = 44;
        (xrs_d0_fingerprint(self.id, text.as_mut_ptr(), &mut len) != 0).then_some(text)
    }

    /// Checks the other side's proof: whether its ID is signed, or None if it is wrong.
    pub unsafe fn verify(&self, data: Option<&[u8]>) -> Option<bool> {
        let mut message = [0u8; 32];
        let mut message_len = message.len();
        let mut issigned = 0;
        let (data, len) = parts(data);
        (xrs_d0_verify(self.id, data, len, message.as_mut_ptr(), &mut message_len, &mut issigned) != 0).then_some(issigned != 0)
    }
}

/// XORs the second key both sides have into the first one.
pub fn mix(key: &mut [u8; DHKEY], other: &[u8; DHKEY]) {
    key.iter_mut().zip(other).for_each(|(a, b)| *a ^= b);
}

/// a slice as the library wants it, null for None
pub fn parts(data: Option<&[u8]>) -> (*const u8, usize) {
    data.map_or((core::ptr::null(), 0), |d| (d.as_ptr(), d.len()))
}

/// GetUntilNul: takes a text off the start of `data`, which becomes None after the last one.
pub fn take_text<'a>(data: &mut Option<&'a [u8]>) -> Option<&'a [u8]> {
    let all = data.take()?;
    let end = all.iter().position(|&c| c == 0)?;
    if end + 1 < all.len() {
        *data = Some(&all[end + 1..]);
    }
    Some(&all[..end])
}

/// a "d0pk\key\value..." message
pub struct Message<'a> {
    info: &'a [u8],
    /// what is behind the text
    pub data: Option<&'a [u8]>,
}

impl<'a> Message<'a> {
    pub fn new(packet: &'a [u8]) -> Option<Self> {
        if packet.len() <= 5 || !packet.starts_with(b"d0pk\\") {
            return None;
        }
        let mut data = Some(packet);
        take_text(&mut data);
        Some(Message { info: &packet[4..], data })
    }

    /// None if it is missing or empty
    pub fn value(&self, key: &str) -> Option<&'a [u8]> {
        info_value(self.info, key)
    }

    /// the number of the handshake, negative if there is none
    pub fn id(&self) -> c_int {
        self.value("id").map_or(-1, atoi)
    }

    /// Whether it is message `step` of handshake `h`, otherwise what is wrong.
    pub fn check(&self, h: &Handshake, step: c_int) -> Result<(), [u8; 128]> {
        let id = self.id();
        let mut text = [0; 128];
        let mut p = Print::new(&mut text);
        if id >= 0 && h.cdata_id != id {
            p.put(b"Got d0pk\\id\\").int(id as i64, 0).put(b" when expecting ").int(h.cdata_id as i64, 0).finish();
        } else if h.next_step != step {
            p.put(b"Got d0pk\\cnt\\").int(step as i64, 0).put(b" when expecting ").int(h.next_step as i64, 0).finish();
        } else {
            return Ok(());
        }
        Err(text)
    }
}

/// InfoString_GetValue, None for an empty value
pub fn info_value<'a>(info: &'a [u8], key: &str) -> Option<&'a [u8]> {
    Some(infostring::value(info, key.as_bytes(), 16383)).filter(|v| !v.is_empty())
}

/// the answer to a message
pub struct Output<'a> {
    buffer: &'a mut [u8],
    /// where the next text goes
    at: usize,
    /// The C's *len_out: how much fits behind `at`. The library then sets it to the length of what it wrote there.
    room: usize,
    /// length of the finished answer; None: the caller's variable stays as it is
    pub length: Option<usize>,
}

impl<'a> Output<'a> {
    pub fn new(buffer: &'a mut [u8]) -> Self {
        let room = buffer.len();
        Output { buffer, at: 0, room, length: None }
    }

    /// PutWithNul: a text and its terminator, or nothing if there isn't enough room
    pub fn text(&mut self, text: &[u8]) {
        if text.len() < self.room {
            self.buffer[self.at..self.at + text.len()].copy_from_slice(text);
            self.buffer[self.at + text.len()] = 0;
            self.at += text.len() + 1;
            self.room -= text.len() + 1;
        }
    }

    /// The text of message `step`, with "aes" if it says that.
    pub fn message(&mut self, step: c_int, id: c_int, aes: Option<bool>) {
        let mut text = [0; 128];
        let mut p = Print::new(&mut text);
        p.put(b"d0pk\\cnt\\").int(step as i64, 0).put(b"\\id\\").int(id as i64, 0);
        if let Some(aes) = aes {
            p.put(b"\\aes\\").int(aes as i64, 0);
        }
        p.finish();
        self.text(until_nul(&text));
    }

    /// Lets the library write something behind the text: whether that worked.
    pub unsafe fn library(&mut self, write: impl FnOnce(*mut u8, *mut usize) -> c_int) -> bool {
        let rest = &mut self.buffer[self.at..];
        let mut len = self.room;
        let ok = write(rest.as_mut_ptr(), &mut len) != 0;
        self.room = len.min(rest.len());
        ok
    }

    /// The answer is complete, with what the library wrote.
    pub fn finish(&mut self) -> c_int {
        self.at += self.room;
        self.finish_text()
    }

    /// The answer is complete, and has only texts.
    pub fn finish_text(&mut self) -> c_int {
        self.length = Some(self.at);
        DISCARD
    }

    /// "challenge " alone, which is not a new challenge but the end of the handshake.
    pub fn challenge(&mut self) {
        self.text(b"challenge ");
        self.length = Some(self.at - 1);
    }

    /// "reject " and a text, in place of all else
    pub fn reject(&mut self, text: &CStr) {
        if self.room != 0 {
            Print::new(&mut self.buffer[..self.room]).put(b"reject ").put(text.to_bytes()).finish();
        }
        self.length = Some(until_nul(self.buffer).len());
    }

    /// No answer, only a message for developers (NUL-terminated).
    pub unsafe fn nothing(&mut self, text: &[u8]) -> c_int {
        self.length = Some(0);
        Con_DPrintf(c"%s\n".as_ptr(), text.as_ptr());
        DISCARD
    }
}
