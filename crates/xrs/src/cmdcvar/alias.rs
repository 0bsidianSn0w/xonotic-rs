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

//! What the commands alias, unalias and toggle do to the list of aliases, and which value toggle picks.

use super::engine::{libc, xrs_cvar_alloc, xrs_cvar_free, Con_Printf};
use super::find::compare;
use super::index::ALIASES;
use super::types::*;
use crate::sys::cvar_s;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_void};
use core::mem::size_of;
use core::ptr::{addr_of, addr_of_mut, null_mut};

/// Cmd_Alias_f with a name that isn't too long: creates or changes the alias. Its value is the rest of the arguments,
/// with a space between them and a line end. If that is longer than a console line, the alias is returned without a
/// value, and the C cuts it (and says so); otherwise null.
///
/// # Safety
/// `cmd` is an interpreter of the engine with an alias command in it, of at least two arguments.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_alias(cmd: *const CmdState) -> *mut Alias {
    let cmd = &*cmd;
    let name = cmd.argv(1);
    // the list is sorted: the alias is where the search ends, or belongs there
    let mut link = addr_of_mut!((*cmd.userdefined).alias);
    let mut order = -1;
    while !(*link).is_null() {
        order = compare(addr_of!((**link).name) as *const c_char, name);
        if order >= 0 {
            break;
        }
        link = addr_of_mut!((**link).next);
    }
    let alias = if order == 0 {
        xrs_cvar_free((**link).value as *mut c_void);
        *link
    } else {
        let a = xrs_cvar_alloc(size_of::<Alias>()) as *mut Alias;
        let n = bytes(name).len().min(MAX_ALIAS_NAME - 1);
        core::ptr::copy_nonoverlapping(name, addr_of_mut!((*a).name) as *mut c_char, n);
        (*a).next = *link;
        *link = a;
        (*addr_of_mut!(ALIASES)).added(cmd.userdefined as *const (), a);
        a
    };

    let args = cmd.argv.get(2..cmd.argc as usize).unwrap_or(&[]);
    // with a separator or the line end behind each, and the terminator
    let size = args.iter().map(|a| bytes(*a).len() + 1).sum::<usize>().max(1) + 1;
    if size > MAX_INPUTLINE {
        (*alias).value = null_mut();
        return alias;
    }
    let value = xrs_cvar_alloc(size) as *mut u8;
    let mut n = 0;
    for a in args {
        let a = bytes(*a);
        core::ptr::copy_nonoverlapping(a.as_ptr(), value.add(n), a.len());
        n += a.len() + 1;
        *value.add(n - 1) = b' ';
    }
    *value.add(size - 2) = b'\n';
    *value.add(size - 1) = 0;
    (*alias).value = value as *mut c_char;
    null_mut()
}

/// Cmd_UnAlias_f: removes the aliases that are named, but not those the game started with
///
/// # Safety
/// `cmd` is an interpreter of the engine with a command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_unalias(cmd: *const CmdState) {
    let cmd = &*cmd;
    for i in 1..cmd.argc as usize {
        let name = cmd.argv(i);
        let mut link = addr_of_mut!((*cmd.userdefined).alias);
        let mut order = -1;
        while !(*link).is_null() {
            order = compare(addr_of!((**link).name) as *const c_char, name);
            if order >= 0 {
                break;
            }
            link = addr_of_mut!((**link).next);
        }
        let alias = *link;
        if order != 0 || (*alias).initstate {
            Con_Printf(c"unalias: %s alias not found\n".as_ptr(), name);
            continue;
        }
        *link = (*alias).next;
        (*addr_of_mut!(ALIASES)).removed();
        xrs_cvar_free((*alias).value as *mut c_void);
        xrs_cvar_free(alias as *mut c_void);
    }
}

/// The value Cmd_Toggle_f sets `var` to: 0 or 1, 0 or the one named, or the next of those named.
///
/// # Safety
/// `cmd` is an interpreter of the engine with a toggle command in it that names `var`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_toggle_value(cmd: *const CmdState, var: *const cvar_s) -> *const c_char {
    let (cmd, var) = (&*cmd, &*var);
    let (off, on) = (c"0".as_ptr(), c"1".as_ptr());
    match cmd.argc {
        ..=2 if var.integer != 0 => off,
        ..=2 => on,
        3 if var.integer != libc::atoi(cmd.argv(2)) && var.integer == 0 => cmd.argv(2),
        3 => off,
        n => {
            let values = &cmd.argv[2..n as usize];
            let current = values.iter().position(|v| libc::strcmp(var.string, *v) == 0);
            // back to the first after the last, and if it has none of them
            values[current.map_or(0, |i| (i + 1) % values.len())]
        }
    }
}
