// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! CL_ExaminePrintString: replies to "ping" and "status" that come as printed text. Pings go to the scoreboard, and the
//! names and addresses of a status report to the IP log.
//!
//! The text arrives one line per message, with anything the server likes in it.

use super::engine::{xrs_clcb_iplog_add, Con_DPrintf, Con_Printf};
use super::env::*;
use crate::netchan::text::{atoi, until_nul};
use crate::sys::cl_parsingtextmode_t::{self, *};
use core::ffi::{c_char, c_int};
use core::mem::MaybeUninit;

/// the next client with a name, or cl.maxclients
unsafe fn next_player(e: &Env, mut i: c_int) -> c_int {
    while i < (*e.cl).maxclients && (*e.score(i)).name[0] == 0 {
        i += 1;
    }
    i
}

fn is_digit(c: Option<&u8>) -> bool {
    c.is_some_and(u8::is_ascii_digit)
}

/// `text`: up to its NUL, and that is in memory too. False: keep it out of the console.
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn examine(e: &Env, text: &[u8]) -> bool {
    let cl = e.cl;
    if text == b"Client ping times:\n" {
        (*cl).parsingtextmode = CL_PARSETEXTMODE_PING;
        // hide ping reports in demos
        if *e.demoplayback {
            (*cl).parsingtextexpectingpingforscores = 1;
        }
        (*cl).parsingtextplayerindex = next_player(e, 0);
        if (*cl).parsingtextplayerindex >= (*cl).maxclients {
            // should never happen, the client itself should be there
            Con_Printf(c"ping reply but empty scoreboard?!?\n".as_ptr());
            (*cl).parsingtextmode = CL_PARSETEXTMODE_NONE;
            (*cl).parsingtextexpectingpingforscores = 0;
        }
        let hide = (*cl).parsingtextexpectingpingforscores != 0;
        (*cl).parsingtextexpectingpingforscores = if hide { 2 } else { 0 };
        return !hide;
    }
    if text.starts_with(b"host:    ") {
        (*cl).parsingtextmode = CL_PARSETEXTMODE_STATUS;
        (*cl).parsingtextplayerindex = 0;
        return true;
    }
    match (*cl).parsingtextmode {
        CL_PARSETEXTMODE_PING => ping(e, text),
        CL_PARSETEXTMODE_STATUS if text.starts_with(b"players: ") => {
            (*cl).parsingtextmode = CL_PARSETEXTMODE_STATUS_PLAYERID;
            (*cl).parsingtextplayerindex = 0;
            true
        }
        CL_PARSETEXTMODE_STATUS => {
            if !text.windows(2).any(|w| w == b": ") {
                (*cl).parsingtextmode = CL_PARSETEXTMODE_NONE; // status report ended
            }
            true
        }
        CL_PARSETEXTMODE_STATUS_PLAYERID => {
            // if anything goes wrong, this is not a status report
            (*cl).parsingtextmode = player_id(e, text).unwrap_or(CL_PARSETEXTMODE_NONE);
            true
        }
        CL_PARSETEXTMODE_STATUS_PLAYERIP => {
            player_ip(e, text);
            true
        }
        _ => true,
    }
}

/// "#12 name frags time": the number. The name follows, but it isn't needed.
unsafe fn player_id(e: &Env, text: &[u8]) -> Option<cl_parsingtextmode_t> {
    if text.first() != Some(&b'#') || !is_digit(text.get(1)) {
        return None;
    }
    (*e.cl).parsingtextplayerindex = atoi(&text[1..]).wrapping_sub(1);
    let end = 1 + text[1..].iter().take_while(|c| c.is_ascii_digit()).count();
    (text.get(end) == Some(&b' ')).then_some(CL_PARSETEXTMODE_STATUS_PLAYERIP)
}

/// "   address"
unsafe fn player_ip(e: &Env, text: &[u8]) {
    let cl = e.cl;
    (*cl).parsingtextmode = CL_PARSETEXTMODE_NONE;
    if text.first() != Some(&b' ') {
        return;
    }
    let start = text.iter().take_while(|&&c| c == b' ').count();
    let address = &text[start..];
    let address = &address[..address.iter().position(|&c| c == b'\n').unwrap_or(address.len())];
    let i = (*cl).parsingtextplayerindex;
    // "botclient" is valid, but bots aren't interesting; the number may be anything
    if address != b"botclient" && i >= 0 && i < (*cl).maxclients && (*e.score(i)).name[0] != 0 {
        let mut copy = MaybeUninit::<[c_char; MAX_INPUTLINE]>::uninit();
        let copy = copy.as_mut_ptr() as *mut c_char;
        let len = address.len().min(MAX_INPUTLINE - 1);
        core::ptr::copy_nonoverlapping(address.as_ptr(), copy as *mut u8, len);
        *copy.add(len) = 0;
        xrs_clcb_iplog_add(copy, (&raw const (*e.score(i)).name) as *const c_char);
    }
    (*cl).parsingtextmode = CL_PARSETEXTMODE_STATUS_PLAYERID;
}

/// "  12 name"
unsafe fn ping(e: &Env, text: &[u8]) -> bool {
    let cl = e.cl;
    let expected = (*cl).parsingtextexpectingpingforscores != 0;
    // another line of the report follows
    let go_on = |cl: *mut crate::sys::client_state_t| {
        (*cl).parsingtextmode = CL_PARSETEXTMODE_PING;
        (*cl).parsingtextexpectingpingforscores = expected as c_int;
        !expected
    };
    // if anything goes wrong, this is not a ping report
    (*cl).parsingtextexpectingpingforscores = 0;
    (*cl).parsingtextmode = CL_PARSETEXTMODE_NONE;
    let number = &text[text.iter().take_while(|&&c| c == b' ').count()..];
    let digits = number.iter().take_while(|&&c| c.is_ascii_digit() || c == b'-').count();
    if digits == 0 || number.get(digits) != Some(&b' ') {
        return true;
    }
    let ping = atoi(number);
    let reply = &number[digits + 1..];
    let i = (*cl).parsingtextplayerindex;
    let mut name: &[u8] = b"\0";
    if i < (*cl).maxclients {
        let score = e.score(i);
        name = core::slice::from_raw_parts(&raw const (*score).name as *const u8, MAX_QPATH);
        // Up to where they differ: some servers append " READY" and the like to the name in the scoreboard, but not
        // here. (Without a line end the C went on behind the end of both texts if they were the same.)
        let same = until_nul(name).iter().zip(reply).take_while(|(a, b)| a == b).count();
        if reply.get(same) == Some(&b'\n') {
            (*score).qw_ping = ping.clamp(0, 9999);
            (*cl).parsingtextplayerindex = next_player(e, i + 1);
            return go_on(cl);
        }
    }
    if reply.starts_with(b"unconnected\n") {
        return go_on(cl);
    }
    // (the C printed what is behind the scoreboard when all players had been seen)
    Con_DPrintf(c"player names '%s' and '%s' didn't match\n".as_ptr(), name.as_ptr(), reply.as_ptr());
    true
}
