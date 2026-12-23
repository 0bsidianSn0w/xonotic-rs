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

//! Remote console passwords (RCon_Authenticate). rcon_password allows everything, rcon_restricted_password the
//! commands in rcon_restricted_commands. Both may be lists: "user1:pass1 user2:pass2", where the client sends (or
//! hashes with) the whole "user1:pass1".

use super::address::Address;
use super::engine::{matchpattern_with_separator, xrs_net_rcon_time_ok};
use super::md4::hmac_md4;
use super::text::{cstr, Print};
use crate::msg::token::xrs_com_parsetoken_console;
use core::ffi::{c_char, c_int, c_uint};

/// challenge_t
#[repr(C)]
pub struct Challenge {
    address: Address,
    /// 0: used up or never set
    time: f64,
    string: [u8; 12],
}

/// xrs_netrcon_t of netconn.c
#[repr(C)]
pub struct Rcon {
    /// rcon_password, rcon_restricted_password, rcon_restricted_commands
    password: *const c_char,
    restricted_password: *const c_char,
    restricted_commands: *const c_char,
    challenges: *mut [Challenge; 128],
    /// com_token and com_token_len
    token: *mut c_char,
    token_len: *mut c_uint,
}

/// how the client proves that it knows the password
const TIME: c_int = 0;
const CHALLENGE: c_int = 1;
const PLAINTEXT: c_int = 2;

struct Proof<'a> {
    kind: c_int,
    peer: &'a Address,
    /// the password, or 16 bytes of HMAC-MD4 with it
    password: *const c_char,
    /// what the HMAC is over: the time or challenge, and the command
    signed: &'a [u8],
}

impl Proof<'_> {
    unsafe fn hash_matches(&self, password: &[u8]) -> bool {
        hmac_md4(password, self.signed) == *(self.password as *const [u8; 16])
    }

    /// Whether it proves `password`, which is not empty. A challenge that did is used up.
    unsafe fn matches(&self, password: &[u8], rcon: &Rcon) -> bool {
        match self.kind {
            TIME => xrs_net_rcon_time_ok(self.signed.as_ptr() as *const c_char) && self.hash_matches(password),
            CHALLENGE => {
                // the challenge's 11 characters are enough (strncmp, which a terminator ends)
                let Some(sent) = self.signed.get(..11) else { return false };
                let same = |c: &Challenge| {
                    let n = c.string[..11].iter().position(|&b| b == 0).map_or(11, |n| n + 1);
                    c.string[..n] == sent[..n]
                };
                let Some(c) = (*rcon.challenges).iter_mut().find(|c| c.time > 0.0 && self.peer.same(&c.address) && same(c)) else { return false };
                if !self.hash_matches(password) {
                    return false;
                }
                c.time = 0.0;
                true
            }
            PLAINTEXT => cstr(self.password) == password,
            _ => false,
        }
    }
}

/// the entry of a password list that the proof fits
unsafe fn find<'a>(list: &'a [u8], proof: &Proof, rcon: &Rcon) -> Option<&'a [u8]> {
    for entry in list.split(|&c| c == b' ') {
        if !entry.is_empty() && proof.matches(entry, rcon) {
            return Some(entry);
        }
    }
    None
}

/// whether rcon_restricted_commands allows this command (NUL-terminated in memory)
unsafe fn allowed(command: &[u8], rcon: &Rcon) -> bool {
    let quotes = command.contains(&b'"');
    let mut patterns = rcon.restricted_commands;
    while xrs_com_parsetoken_console(&mut patterns, rcon.token, rcon.token_len) {
        let token = cstr(rcon.token);
        let ok = if token.contains(&b'*') || token.contains(&b'?') {
            // A * stands for one argument. Not with quotes, they could hide more of them.
            !quotes && matchpattern_with_separator(command.as_ptr() as *const c_char, rcon.token, 1, c" ".as_ptr(), true) != 0
        } else if token.contains(&b' ') {
            command == token
        } else {
            // the command alone, with any arguments
            command.strip_prefix(token).is_some_and(|rest| matches!(rest, [] | [b' ', ..]))
        };
        if ok {
            return true;
        }
    }
    false
}

/// RCon_Authenticate: false if the commands may not run. If they may, `out` says as whom. `commands` are
/// NUL-terminated texts in a row, `length` bytes in all.
///
/// # Safety
/// `rcon` points to the engine's globals. `password` is a NUL-terminated text (PLAINTEXT) or 16 bytes; `signed` has
/// `signed_length` bytes and a terminator behind them, or is null for PLAINTEXT. `out` has `size` bytes, not 0.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_rcon_authenticate(rcon: &Rcon, peer: &Address, kind: c_int, password: *const c_char, commands: *const u8, length: usize, signed: *const u8, signed_length: c_int, out: *mut u8, size: usize) -> bool {
    let signed = if signed.is_null() { &[][..] } else { core::slice::from_raw_parts(signed, signed_length.max(0) as usize) };
    let proof = Proof { kind, peer, password, signed };
    let commands = core::slice::from_raw_parts(commands, length);

    let mut list = cstr(rcon.password);
    let mut restricted: &[u8] = b"";
    let entry = match find(list, &proof, rcon) {
        Some(entry) => entry,
        None => {
            list = cstr(rcon.restricted_password);
            restricted = b"restricted ";
            let Some(entry) = find(list, &proof, rcon) else { return false };
            // nothing that could start another command
            if commands.iter().any(|&c| matches!(c, 1..=31 | b';')) {
                return false;
            }
            if let Some((_, commands)) = commands.split_last() {
                if !commands.split(|&c| c == 0).all(|c| c.is_empty() || allowed(c, rcon)) {
                    return false;
                }
            }
            entry
        }
    };

    let mut p = Print::new(core::slice::from_raw_parts_mut(out, size));
    p.put(restricted).put(b"rcon");
    // names are only told if there are several entries (or a space, at least)
    if list.contains(&b' ') {
        if let Some(colon) = entry.iter().position(|&c| c == b':') {
            p.put(b" (username ").put(&entry[..colon]).put(b")");
        }
    }
    p.finish();
    true
}

