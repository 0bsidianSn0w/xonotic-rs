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

//! Cmd_TokenizeString: splits a command into its arguments.

use super::engine::{com_token, com_token_len, Con_Printf};
use super::types::{CmdState, MAX_ARGS, TOKENIZE_LENGTH};
use super::engine::warn_text;
use crate::msg::token::xrs_com_parsetoken_console;
use core::ffi::{c_char, c_int};
use core::ptr::{addr_of, addr_of_mut, null};

/// Cmd_TokenizeString. The arguments go into the command buffer's tokenizebuffer, behind those of commands that are
/// still running; more than MAX_ARGS are dropped.
///
/// # Safety
/// `cmd` is an interpreter of the engine, `text` NUL-terminated and valid as long as the command runs (cmdline and
/// args point into it).
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_tokenize(cmd: *mut CmdState, mut text: *const c_char) {
    let cmd = &mut *cmd;
    let cbuf = cmd.cbuf;
    cmd.argc = 0;
    cmd.args = null();
    cmd.cmdline = null();
    loop {
        while matches!(*text as u8, b' ' | b'\t') {
            text = text.add(1);
        }
        // a command ends with its line
        if matches!(*text as u8, 0 | b'\n' | b'\r') {
            return;
        }
        if cmd.argc == 0 {
            cmd.cmdline = text;
        }
        if cmd.argc == 1 {
            cmd.args = text;
        }
        if !xrs_com_parsetoken_console(&mut text, addr_of_mut!(com_token) as *mut c_char, addr_of_mut!(com_token_len)) {
            return;
        }
        if (cmd.argc as usize) < MAX_ARGS {
            let size = com_token_len as usize + 1;
            let pos = (*cbuf).tokenizebufferpos as usize;
            if pos + size > TOKENIZE_LENGTH {
                Con_Printf(warn_text!("Cmd_TokenizeString: ran out of %i character buffer space for command arguments\n"), TOKENIZE_LENGTH as c_int);
                return;
            }
            let arg = (addr_of_mut!((*cbuf).tokenizebuffer) as *mut c_char).add(pos);
            core::ptr::copy_nonoverlapping(addr_of!(com_token) as *const c_char, arg, size);
            cmd.argv[cmd.argc as usize] = arg;
            (*cbuf).tokenizebufferpos += size as c_int;
            cmd.argc += 1;
        }
    }
}
