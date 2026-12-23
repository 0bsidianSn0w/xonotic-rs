// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cvar.c of DarkPlaces; the original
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

//! Cvar_WriteVariables: the cvars in the config file.

use super::engine::FS_Printf;
use super::expand::{quote, Quoted};
use super::types::*;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_void};

/// room for a line whose name and value are as long as they can be
const LONGEST: usize = 2 * MAX_INPUTLINE + 16;
/// The C wrote each line by itself, with a system call each. Here they are collected up to this size.
const BUFFER: usize = 2 * LONGEST;

/// Writes the archived cvars that differ from their default, or were created in the console without one.
///
/// # Safety
/// `cvars` is the engine's, `file` open for writing.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_write_variables(cvars: *const CvarState, file: *mut c_void) {
    let mut buf = [0u8; BUFFER];
    let mut n = 0;
    let mut p = (*cvars).vars;
    while !p.is_null() {
        let var = &*p;
        p = var.next;
        if var.flags & CF_ARCHIVE == 0 {
            continue;
        }
        let (string, allocated) = (bytes(var.string), var.flags & CF_ALLOCATED != 0);
        if string == bytes(var.defstring) && !(allocated && var.flags & CF_DEFAULTSET == 0) {
            continue;
        }
        if n + LONGEST > BUFFER {
            buf[n] = 0;
            FS_Printf(file, c"%s".as_ptr(), buf.as_ptr() as *const c_char);
            n = 0;
        }
        let mut put = |s: &[u8]| {
            buf[n..n + s.len()].copy_from_slice(s);
            n += s.len();
        };
        put(if allocated { b"seta \"" } else { b"\"" });
        // each cut to what the C had room for
        quote(bytes(var.name), Quoted::ALL, MAX_INPUTLINE - 1, &mut put);
        put(b"\" \"");
        quote(string, Quoted::ALL, MAX_INPUTLINE - 1, &mut put);
        put(b"\"\n");
    }
    if n > 0 {
        buf[n] = 0;
        FS_Printf(file, c"%s".as_ptr(), buf.as_ptr() as *const c_char);
    }
}
