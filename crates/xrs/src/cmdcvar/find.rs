// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Console commands and cvars (replaces the text handling and the lookups of engine/cmd.c and engine/cvar.c).

//! Finding commands and aliases by name. Both are kept in linked lists, those of aliases and of the engine's commands
//! sorted by strcmp, which tells where a search can stop. The names of commands made by QuakeC are its strings, which
//! can change, so their list is always searched to its end.

use super::engine::{cmd_local, libc::strcmp};
use super::index::{ALIASES, FUNCTIONS};
use super::types::{Alias, CmdState, Function};
use core::ffi::c_char;
use core::ptr::{addr_of_mut, null_mut};

/// strcmp, deciding on the first character when possible
#[inline(always)]
pub(super) unsafe fn compare(a: *const c_char, b: *const c_char) -> i32 {
    match *a as u8 as i32 - *b as u8 as i32 {
        0 => strcmp(a, b),
        d => d,
    }
}

/// how a name in a list compares with the one that is looked for
#[derive(PartialEq)]
enum Match {
    /// equal, ignoring case (strcasecmp)
    Yes,
    No,
    /// no, and no name that sorts behind this one can be
    Past,
}

/// Of all names that match, the one in lower case sorts last: a name that sorts behind it is past them all.
#[inline(always)]
unsafe fn match_name(mut name: *const u8, mut wanted: *const u8) -> Match {
    let mut before = false;
    loop {
        let (c, w) = (*name, (*wanted).to_ascii_lowercase());
        if c != w {
            if c.to_ascii_lowercase() != w {
                return if before || c < w { Match::No } else { Match::Past };
            }
            // an upper case letter: this name sorts before the lower case one
            before = true;
        } else if c == 0 {
            return Match::Yes;
        }
        name = name.add(1);
        wanted = wanted.add(1);
    }
}

/// Cmd_Exists (case matters)
///
/// # Safety
/// `cmd` is an interpreter of the engine, `name` NUL-terminated.
pub(super) unsafe fn command_exists(cmd: &CmdState, name: *const c_char) -> bool {
    let mut func = (*cmd.userdefined).qc_functions;
    while !func.is_null() {
        if compare(name, (*func).name) == 0 {
            return true;
        }
        func = (*func).next;
    }
    func = cmd.engine_functions;
    while !func.is_null() {
        let c = compare(name, (*func).name);
        if c <= 0 {
            return c == 0;
        }
        func = (*func).next;
    }
    false
}

/// Cmd_Exists
///
/// # Safety
/// `cmd` is an interpreter of the engine, `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_exists(cmd: *const CmdState, name: *const c_char) -> bool {
    command_exists(&*cmd, name)
}

/// The first command from `func` on with this name, ignoring case; null if there is none. `sorted`: the list is the
/// engine's commands.
///
/// # Safety
/// `func` is null or part of a list of commands, `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_find_function(mut func: *mut Function, name: *const c_char, sorted: bool) -> *mut Function {
    while !func.is_null() {
        match match_name((*func).name as *const u8, name as *const u8) {
            Match::Yes => break,
            Match::Past if sorted => return null_mut(),
            _ => func = (*func).next,
        }
    }
    func
}

/// strcasecmp(a, b) == 0
#[inline]
pub(super) unsafe fn first_match(a: *const c_char, b: *const c_char) -> bool {
    match_name(a as *const u8, b as *const u8) == Match::Yes
}

/// The first of the engine's commands with this name, ignoring case; null if there is none.
///
/// # Safety
/// `cmd` is an interpreter of the engine, `name` NUL-terminated.
#[inline]
pub(super) unsafe fn find_engine_function(cmd: *const CmdState, name: *const c_char) -> *mut Function {
    let list = (*cmd).engine_functions;
    if cmd == cmd_local {
        (*addr_of_mut!(FUNCTIONS)).find(cmd as *const (), list, name)
    } else {
        xrs_cmd_find_function(list, name, true)
    }
}

/// The first alias with this name, ignoring case; null if there is none.
///
/// # Safety
/// `cmd` is an interpreter of the engine, `name` NUL-terminated.
#[inline]
pub(super) unsafe fn find_alias(cmd: *const CmdState, name: *const c_char) -> *mut Alias {
    let list = (*(*cmd).userdefined).alias;
    if list.is_null() {
        return list;
    }
    (*addr_of_mut!(ALIASES)).find((*cmd).userdefined as *const (), list, name)
}
