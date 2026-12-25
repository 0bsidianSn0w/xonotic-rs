// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.c and engine/common.c (dp_ustr2stp) of DarkPlaces; the original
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

//! Running commands: from the command buffer, and a single one.

use super::buffer;
use super::engine::*;
use super::expand::{xrs_cmd_execute_alias, xrs_cmd_preprocess};
use super::find::{find_alias, find_engine_function, xrs_cmd_find_function};
use super::set::command as cvar_command;
use super::tokenize::xrs_cmd_tokenize;
use super::types::*;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_uint, CStr};
use core::mem::MaybeUninit;
use core::ptr::{addr_of, addr_of_mut, null, null_mut};

/// src_client: came in over a net connection
const SRC_CLIENT: c_uint = 0;
const SRC_LOCAL: c_uint = 1;

/// Cmd_ExecuteString: runs one command: all functions of QuakeC and of the engine with its name until one handles it,
/// then the alias with its name; if there is neither, a cvar.
///
/// # Safety
/// `cmd` is an interpreter of the engine, `text` has `len` bytes and a terminator and lives as long as the command
/// runs. Commands can jump out of this with Host_Error.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_execute_string(cmd: *mut CmdState, text: *const c_char, len: usize, src: c_uint, lock: bool) {
    // what runs in between uses the same interpreter, so there are no references to it here
    let cbuf = (*cmd).cbuf;
    if lock {
        Cbuf_Lock(cbuf);
    }
    let oldpos = (*cbuf).tokenizebufferpos;
    (*cmd).source = src;
    execute(cmd, text, len, src);
    (*cbuf).tokenizebufferpos = oldpos;
    if lock {
        Cbuf_Unlock(cbuf);
    }
}

unsafe fn execute(cmd: *mut CmdState, text: *const c_char, len: usize, src: c_uint) {
    xrs_cmd_tokenize(cmd, text);
    if (*cmd).argc == 0 {
        return;
    }
    let handled = run_function(cmd, text, len, src);
    // clients can't run aliases or change cvars
    if (*cmd).source == SRC_CLIENT {
        if !handled {
            Con_Printf(c"Client \"%s\" tried to execute \"%s\"\n".as_ptr(), xrs_cmd_client_name(), text);
        }
        return;
    }
    // an alias with the name of a command runs after it
    let alias = find_alias(cmd, (*cmd).argv[0]);
    if !alias.is_null() {
        xrs_cmd_execute_alias(cmd, alias);
    } else if !handled && !cvar_command(cmd) && xrs_cmd_tell_unknown() {
        // (not while the game starts, except in Xonotic, which wants to know)
        Con_Printf(warn_text!("Unknown command \"%s\"\n"), (*cmd).argv(0));
    }
}

/// whether a function handled the command
unsafe fn run_function(cmd: *mut CmdState, text: *const c_char, len: usize, src: c_uint) -> bool {
    let mut func = xrs_cmd_find_function((*(*cmd).userdefined).qc_functions, (*cmd).argv[0], false);
    while !func.is_null() {
        if ((*cmd).handle)(cmd, func, text, len, src) {
            return true;
        }
        func = xrs_cmd_find_function((*func).next, (*cmd).argv[0], false);
    }
    func = find_engine_function(cmd, (*cmd).argv[0]);
    while !func.is_null() {
        if ((*cmd).handle)(cmd, func, text, len, src) {
            return true;
        }
        func = xrs_cmd_find_function((*func).next, (*cmd).argv[0], true);
    }
    false
}

/// Cmd_PreprocessAndExecuteString: expands $cvars and runs the command. alias and bind get their text as it is, so
/// that it is expanded when they run.
///
/// # Safety
/// As `xrs_cmd_execute_string`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_preprocess_and_execute(cmd: *mut CmdState, text: *const c_char, len: usize, src: c_uint, lock: bool) {
    let white = |c: u8| matches!(c, b' ' | b'\t' | b'\r' | b'\n');
    let mut start = text as *const u8;
    while white(*start) {
        start = start.add(1);
    }
    // (stops at the terminator)
    let is = |name: &[u8]| (0..name.len()).all(|i| *start.add(i) == name[i]) && white(*start.add(name.len()));
    if is(b"alias") || is(b"bind") || is(b"in_bind") {
        xrs_cmd_execute_string(cmd, text, len, src, lock);
        return;
    }
    let mut expanded = MaybeUninit::<[c_char; MAX_INPUTLINE]>::uninit();
    let expanded = expanded.as_mut_ptr() as *mut c_char;
    let len = xrs_cmd_preprocess(cmd, text, expanded, MAX_INPUTLINE as c_uint, null());
    if len != 0 {
        xrs_cmd_execute_string(cmd, expanded, len, src, lock);
    }
}

/// Cbuf_Execute: runs the commands of the buffer until it is empty or one says to wait for the next frame. After
/// `limit` commands (if the check for it is on) something must run for ever, and the buffer is cleared.
///
/// # Safety
/// `cbuf` is the engine's. Commands can jump out of this with Host_Error.
#[no_mangle]
pub unsafe extern "C" fn xrs_cbuf_execute(cbuf: *mut CmdBuf, limit: c_uint) {
    // commands that jumped out left their arguments
    (*cbuf).tokenizebufferpos = 0;
    let mut count: c_uint = 0;
    let start = addr_of!((*cbuf).start);
    while !List::is_empty(start) {
        // it stays in the list while it runs; what it inserts goes in front of it
        let current = (*start).next as *mut CmdInput;
        (*current).pending = false;
        xrs_cmd_preprocess_and_execute((*current).source, (*current).text, (*current).length, SRC_LOCAL, false);
        (*cbuf).size = (*cbuf).size.wrapping_sub((*current).length);
        List::move_tail(current as *mut List, addr_of_mut!((*cbuf).free));
        if (*cbuf).wait {
            (*cbuf).wait = false;
            break;
        }
        count = count.wrapping_add(1);
        if count == limit && prvm_runawaycheck {
            Con_Printf(warn_text!("Cbuf_Execute: runaway loop counter hit limit of %d commands, clearing command buffers!\n"), count as c_int);
            buffer::xrs_cbuf_clear(cbuf);
        }
    }
}

/// Cbuf_Execute_Deferred: adds the commands of defer whose time has come to the buffer
///
/// # Safety
/// `cbuf` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cbuf_execute_deferred(cbuf: *mut CmdBuf, realtime: f64) {
    let passed = realtime - (*cbuf).deferred_oldtime;
    if !(0.0..=1800.0).contains(&passed) {
        // (NaN never comes here)
        (*cbuf).deferred_oldtime = realtime;
    }
    let passed = (realtime - (*cbuf).deferred_oldtime) as f32;
    if (passed as f64) < 1.0 / 128.0 {
        return;
    }
    (*cbuf).deferred_oldtime = realtime;
    let head = addr_of_mut!((*cbuf).deferred);
    let mut node = (*head).next;
    while node != head {
        let next = (*node).next;
        let current = node as *mut CmdInput;
        (*current).delay -= passed;
        if (*current).delay <= 0.0 {
            buffer::xrs_cbuf_add_text((*current).source, (*current).text);
            // the last command is complete
            let start = addr_of_mut!((*cbuf).start);
            if !List::is_empty(start) {
                (*((*start).prev as *mut CmdInput)).pending = false;
            }
            List::move_tail(node, addr_of_mut!((*cbuf).free));
            (*cbuf).size = (*cbuf).size.wrapping_sub((*current).length);
        }
        node = next;
    }
}

/// Cmd_CheckParm: the number of the argument that is `parm`, ignoring case, or 0
///
/// # Safety
/// `cmd` is an interpreter of the engine, `parm` null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_checkparm(cmd: *const CmdState, parm: *const c_char) -> c_int {
    if parm.is_null() {
        Con_Printf(warn_text!("Cmd_CheckParm: NULL"));
        return 0;
    }
    let (cmd, parm) = (&*cmd, bytes(parm));
    (1..cmd.argc).find(|&i| bytes(cmd.argv(i as usize)).eq_ignore_ascii_case(parm)).unwrap_or(0)
}

/// Cmd_StuffCmds_f: runs the commands of the command line, those that start with a + and what follows them up to the
/// next + or -. Only once.
///
/// # Safety
/// `cmd` is an interpreter of the engine with the command in it, `argv` has `argc` strings or nulls, `done` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_stuffcmds(cmd: *mut CmdState, argc: c_int, argv: *const *const c_char, done: *mut bool) {
    if (*cmd).argc != 1 {
        Con_Print(c"stuffcmds : execute command line parameters\n".as_ptr());
        return;
    }
    if core::mem::replace(&mut *done, true) {
        return;
    }
    // +5 and -1.5 are numbers
    let is_switch = |s: &[u8], signs: &[u8]| s.first().is_some_and(|c| signs.contains(c)) && !s.get(1).is_some_and(|c| c.is_ascii_digit());
    let arg = |i: usize| {
        let p = *argv.add(i);
        (!p.is_null()).then(|| CStr::from_ptr(p).to_bytes())
    };
    // (the C's buffer was one character too short for the longest)
    let mut text: Vec<u8> = Vec::new();
    let argc = argc.max(0) as usize;
    let mut i = 0;
    while i < argc {
        let command = arg(i).filter(|s| is_switch(s, b"+") && text.len() + s.len() - 1 < MAX_INPUTLINE);
        i += 1;
        let Some(command) = command else { continue };
        text.extend_from_slice(&command[1..]);
        while i < argc {
            if let Some(s) = arg(i) {
                if is_switch(s, b"+-") || text.len() + s.len() + 4 > MAX_INPUTLINE - 1 {
                    break;
                }
                let quote: &[u8] = if s.contains(&b' ') { b"\"" } else { b"" };
                text.push(b' ');
                text.extend_from_slice(quote);
                text.extend_from_slice(s);
                text.extend_from_slice(quote);
            }
            i += 1;
        }
        text.push(b'\n');
    }
    text.push(0);
    buffer::xrs_cbuf_insert_text(cmd, text.as_ptr() as *const c_char);
}

/// Cmd_Defer_f
///
/// # Safety
/// `cmd` is an interpreter of the engine with the command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_defer(cmd: *mut CmdState) {
    let cbuf = (*cmd).cbuf;
    let deferred = addr_of_mut!((*cbuf).deferred);
    let (argc, first, second) = ((*cmd).argc, (*cmd).argv(1), (*cmd).argv(2));
    if argc == 1 {
        if List::is_empty(deferred) {
            Con_Printf(c"No commands are pending.\n".as_ptr());
        }
        let mut node = (*deferred).next;
        while node != deferred {
            let current = node as *mut CmdInput;
            Con_Printf(c"-> In %9.2f: %s\n".as_ptr(), (*current).delay as f64, (*current).text);
            node = (*node).next;
        }
    } else if argc == 2 && bytes(first).eq_ignore_ascii_case(b"clear") {
        while !List::is_empty(deferred) {
            let node = (*deferred).next;
            (*cbuf).size = (*cbuf).size.wrapping_sub((*(node as *mut CmdInput)).length);
            List::move_tail(node, addr_of_mut!((*cbuf).free));
        }
    } else if argc == 3 && *second != 0 {
        Cbuf_Lock(cbuf);
        buffer::xrs_cbuf_link(cmd, deferred, null_mut(), second, false, bytes(second).len() as c_uint);
        (*((*deferred).prev as *mut CmdInput)).delay = libc::atof(first) as f32;
        Cbuf_Unlock(cbuf);
    } else {
        Con_Printf(c"usage: defer <seconds> <command>\n       defer clear\n".as_ptr());
    }
}
