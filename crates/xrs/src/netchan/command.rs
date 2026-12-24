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

//! Command packets, on both sides: four bytes of 255 and then text. A copy of the text is made, with a terminator, as
//! most of it ends up in C strings; behind the packet there is nothing (the C has old memory there).

use super::state::{Socket, LINE};
use super::{address::Address, sockets::write_bytes};
use core::ffi::{c_char, c_int};
use core::mem::MaybeUninit;

// what crypto.c made of a packet
const MATCH: c_int = 1;
const DISCARD: c_int = 2;
const REPLACE: c_int = 3;

pub const MARK: [u8; 4] = [255; 4];
/// the C's buffer for replies, header and all: NET_HEADERSIZE+NET_MAXMESSAGE+CRYPTO_HEADERSIZE
const REPLY: usize = 8 + 65536 + 31;

/// a command packet's text, and room for what crypto.c answers or replaces it with
pub struct Buffers {
    text: MaybeUninit<[u8; LINE]>,
    reply: MaybeUninit<[u8; REPLY]>,
}

/// the text of a command, with a terminator behind it
pub struct Command<'a> {
    with_nul: &'a mut [u8],
}

impl Command<'_> {
    pub fn text(&self) -> &[u8] {
        &self.with_nul[..self.with_nul.len() - 1]
    }

    /// the text from character `i` on as a C string, which ends at the first NUL
    pub fn chars(&self, i: usize) -> *const c_char {
        self.with_nul[i..].as_ptr() as *const c_char
    }

    /// the text from character `i` on, to change
    pub fn tail(&mut self, i: usize) -> &mut [u8] {
        let end = self.with_nul.len() - 1;
        &mut self.with_nul[i..end]
    }
}

impl Buffers {
    pub fn new() -> Self {
        Buffers { text: MaybeUninit::uninit(), reply: MaybeUninit::uninit() }
    }

    /// Lets crypto.c look at the command first. It may answer, and may take the packet (None) or replace it.
    ///
    /// # Safety
    /// `crypto` writes at most the given number of bytes, and sets it to how many it wrote.
    pub unsafe fn receive(&mut self, data: &[u8], socket: *mut Socket, peer: &Address, crypto: impl FnOnce(*const u8, usize, *mut u8, *mut usize) -> c_int) -> Option<Command<'_>> {
        let data = &data[..data.len().min(LINE - 1)];
        let text = self.text.as_mut_ptr() as *mut u8;
        core::ptr::copy_nonoverlapping(data.as_ptr(), text, data.len());
        *text.add(data.len()) = 0;

        let reply = self.reply.as_mut_ptr() as *mut u8;
        let mut len = REPLY - 4;
        let result = crypto(text, data.len(), reply.add(4), &mut len);
        if matches!(result, MATCH | DISCARD) && len != 0 {
            (reply as *mut [u8; 4]).write(MARK);
            write_bytes(socket, core::slice::from_raw_parts(reply, 4 + len), peer);
        }
        match result {
            DISCARD => None,
            REPLACE => {
                *reply.add(4 + len) = 0;
                Some(Command { with_nul: core::slice::from_raw_parts_mut(reply.add(4), len + 1) })
            }
            _ => Some(Command { with_nul: core::slice::from_raw_parts_mut(text, data.len() + 1) }),
        }
    }
}
