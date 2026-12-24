// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, terencehill, David Knapp (Cloudwalk) and
// bones_was_here (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/keys.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The console commands. keys.c registers them.

use super::bindings::{self, slot, xrs_key_set_binding};
use super::engine::*;
use super::names::xrs_key_from_string;
use super::{history as lines, LINE, MAX_BINDMAPS, MAX_KEYS};
use crate::cmdcvar::types::CmdState;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int};
use core::ptr::{addr_of_mut, null_mut};

/// a whole number as strtol reads it (cut to an int, as in the C), None if there is more text
unsafe fn number(s: *const c_char) -> Option<c_int> {
    let mut end = null_mut();
    let n = strtol(s, &mut end, 0) as c_int;
    (*end == 0).then_some(n)
}

/// a bind map argument; says so if it isn't one
unsafe fn bindmap(s: *const c_char) -> Option<c_int> {
    let map = number(s).filter(|m| (0..MAX_BINDMAPS as c_int).contains(m));
    if map.is_none() {
        Con_Printf(c"%s isn't a valid bindmap\n".as_ptr(), s);
    }
    map
}

unsafe fn invalid_key(s: *const c_char) {
    Con_Printf(c"\"%s\" isn't a valid key\n".as_ptr(), s);
}

unsafe fn set(key: c_int, map: c_int, command: *const c_char) {
    if !xrs_key_set_binding(key, map, command) {
        Con_Printf(c"Key_SetBinding failed for unknown reason\n".as_ptr());
    }
}

unsafe fn unbind(map: c_int, name: *const c_char) {
    match xrs_key_from_string(name) {
        -1 => invalid_key(name),
        key => set(key, map, c"".as_ptr()),
    }
}

/// binds a key, or shows its binding if there is no command
unsafe fn bind(map: c_int, name: *const c_char, command: Option<*const c_char>) {
    let key = xrs_key_from_string(name);
    if key == -1 || key >= MAX_KEYS as c_int {
        return invalid_key(name);
    }
    let Some(command) = command else {
        let bound = *slot(key, map);
        if bound.is_null() {
            Con_Printf(c"\"%s\" is not bound\n".as_ptr(), name);
        } else {
            Con_Printf(c"\"%s\" = \"%s\"\n".as_ptr(), name, bound);
        }
        return;
    };
    // (an argument can't be longer than a line)
    debug_assert!(bytes(command).len() < LINE);
    set(key, map, command);
}

/// # Safety
/// Run by the engine as a console command, like all here.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_in_unbind_f(cmd: *mut CmdState) {
    let cmd = &*cmd;
    if cmd.argc != 3 {
        return Con_Print(c"in_unbind <bindmap> <key> : remove commands from a key\n".as_ptr());
    }
    if let Some(map) = bindmap(cmd.argv(1)) {
        unbind(map, cmd.argv(2));
    }
}

/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_in_bind_f(cmd: *mut CmdState) {
    let cmd = &*cmd;
    if cmd.argc != 3 && cmd.argc != 4 {
        return Con_Print(c"in_bind <bindmap> <key> [command] : attach a command to a key\n".as_ptr());
    }
    if let Some(map) = bindmap(cmd.argv(1)) {
        bind(map, cmd.argv(2), (cmd.argc == 4).then(|| cmd.argv(3)));
    }
}

/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_in_bindmap_f(cmd: *mut CmdState) {
    let cmd = &*cmd;
    if cmd.argc != 3 {
        return Con_Print(c"in_bindmap <bindmap> <fallback>: set current bindmap and fallback\n".as_ptr());
    }
    let Some(fg) = bindmap(cmd.argv(1)) else { return };
    let Some(bg) = bindmap(cmd.argv(2)) else { return };
    bindings::set_maps(fg, bg);
}

/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_in_bindlist_f(cmd: *mut CmdState) {
    let cmd = &*cmd;
    if cmd.argc < 2 {
        (0..MAX_BINDMAPS as c_int).for_each(|map| bindings::print(map));
    } else if let Some(map) = bindmap(cmd.argv(1)) {
        bindings::print(map);
    }
}

/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_bind_f(cmd: *mut CmdState) {
    let cmd = &*cmd;
    if cmd.argc != 2 && cmd.argc != 3 {
        return Con_Print(c"bind <key> [command] : attach a command to a key\n".as_ptr());
    }
    bind(0, cmd.argv(1), (cmd.argc == 3).then(|| cmd.argv(2)));
}

/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_unbind_f(cmd: *mut CmdState) {
    let cmd = &*cmd;
    if cmd.argc != 2 {
        return Con_Print(c"unbind <key> : remove commands from a key\n".as_ptr());
    }
    unbind(0, cmd.argv(1));
}

/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_bindlist_f(_cmd: *mut CmdState) {
    bindings::print(0);
}

/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_unbindall_f(_cmd: *mut CmdState) {
    bindings::unbind_all();
}

/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_history_f(cmd: *mut CmdState) {
    let cmd = &*cmd;
    if cmd.argc <= 1 {
        return lines::list(None);
    }
    if bytes(cmd.argv(1)) == b"-c" {
        // ConBuffer_Clear
        (*addr_of_mut!(history)).lines_count = 0;
        return;
    }
    lines::list(number(cmd.argv(1)));
}
