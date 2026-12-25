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

//! The lists of commands: adding, removing, and going back to those the game started with.

use super::engine::*;
use super::find::compare;
use super::index::{ALIASES, FUNCTIONS};
use super::set::{duplicate, xrs_cvar_restore_init_state, xrs_cvar_save_init_state};
use super::types::*;
use core::ffi::{c_char, c_uint, c_void};
use core::ptr::{addr_of, addr_of_mut};

/// the place of `name` in a list that is sorted by strcmp: in front of the first that isn't smaller
unsafe fn place(mut link: *mut *mut Function, name: *const c_char) -> *mut *mut Function {
    while !(*link).is_null() && compare((**link).name, name) < 0 {
        link = addr_of_mut!((**link).next);
    }
    link
}

/// Cmd_AddCommand, for one interpreter that takes a command with these flags: false if a cvar has the name. Without a
/// `function` it is one of QuakeC.
///
/// # Safety
/// `cmd` is an interpreter of the engine; `name` and `description` NUL-terminated, and stay.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_add(cmd: *mut CmdState, flags: c_uint, name: *const c_char, function: *const c_void, description: *const c_char) -> bool {
    if !super::lookup::find((*cmd).cvars, name, !0).is_null() {
        Con_Printf(warn_text!("Cmd_AddCommand: %s already defined as a var\n"), name);
        return false;
    }
    let quakec = function.is_null();
    let pool = (*cmd).mempool;
    if !quakec {
        let link = place(addr_of_mut!((*cmd).engine_functions), name);
        let mut same = *link;
        while !same.is_null() && compare((*same).name, name) == 0 {
            // (and is added again)
            Con_Printf(warn_text!("Cmd_AddCommand: %s already defined\n"), name);
            same = (*same).next;
        }
        let func = xrs_cmd_alloc(pool, size_of::<Function>()) as *mut Function;
        *func = Function { flags, next: *link, name, description, function, qcfunc: false, overridden: core::ptr::null_mut(), autofunc: false, initstate: false };
        *link = func;
        (*addr_of_mut!(FUNCTIONS)).added(cmd as *const (), func);
        return true;
    }

    // names that are strings of QuakeC can have changed since they were sorted: look at all
    let mut f = (*(*cmd).userdefined).qc_functions;
    while !f.is_null() {
        if compare((*f).name, name) == 0 {
            (*f).qcfunc = true;
        }
        f = (*f).next;
    }
    let func = xrs_cmd_alloc(pool, size_of::<Function>()) as *mut Function;
    // if QuakeC declines to handle it, the engine's command of the name runs
    let mut overridden = (*cmd).engine_functions;
    while !overridden.is_null() && compare((*overridden).name, name) < 0 {
        overridden = (*overridden).next;
    }
    if !overridden.is_null() && compare((*overridden).name, name) != 0 {
        overridden = core::ptr::null_mut();
    }
    if !overridden.is_null() {
        Con_DPrintf(c"Adding QC override of engine command %s\n".as_ptr(), name);
    }
    let link = place(addr_of_mut!((*(*cmd).userdefined).qc_functions), name);
    *func = Function { flags, next: *link, name, description, function, qcfunc: true, overridden, autofunc: false, initstate: false };
    *link = func;
    true
}

/// Cmd_ClearCSQCCommands
///
/// # Safety
/// `cmd` is an interpreter of the engine.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_clear_quakec(cmd: *mut CmdState) {
    let list = addr_of_mut!((*(*cmd).userdefined).qc_functions);
    while !(*list).is_null() {
        let func = *list;
        *list = (*func).next;
        xrs_cvar_free(func as _);
    }
}

/// Cmd_SaveInitState: everything there is now belongs to the start of the game
///
/// # Safety
/// `cmds` has `count` interpreters, `cvars` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_save_init_state(cmds: *const *mut CmdState, count: usize, cvars: *mut CvarState) {
    for i in 0..count {
        let cmd = *cmds.add(i);
        for mut f in [(*(*cmd).userdefined).qc_functions, (*cmd).engine_functions] {
            while !f.is_null() {
                (*f).initstate = true;
                f = (*f).next;
            }
        }
        let mut a = (*(*cmd).userdefined).alias;
        while !a.is_null() {
            (*a).initstate = true;
            (*a).initialvalue = duplicate((*a).value);
            a = (*a).next;
        }
    }
    xrs_cvar_save_init_state(cvars);
}

/// removes the commands of a list that the game didn't start with
unsafe fn restore_functions(mut link: *mut *mut Function) {
    while !(*link).is_null() {
        let f = *link;
        if (*f).initstate {
            link = addr_of_mut!((*f).next);
            continue;
        }
        Con_DPrintf(c"Cmd_RestoreInitState: Destroying command %s\n".as_ptr(), (*f).name);
        *link = (*f).next;
        xrs_cvar_free(f as _);
    }
}

/// Cmd_RestoreInitState: removes what came after xrs_cmd_save_init_state, and gives the rest its value of then
///
/// # Safety
/// As `xrs_cmd_save_init_state`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_restore_init_state(cmds: *const *mut CmdState, count: usize, cvars: *mut CvarState) {
    (*addr_of_mut!(FUNCTIONS)).removed();
    (*addr_of_mut!(ALIASES)).removed();
    let text = |s: *const c_char| if s.is_null() { c"".as_ptr() } else { s };
    for i in 0..count {
        let cmd = *cmds.add(i);
        restore_functions(addr_of_mut!((*(*cmd).userdefined).qc_functions));
        restore_functions(addr_of_mut!((*cmd).engine_functions));
        let mut link = addr_of_mut!((*(*cmd).userdefined).alias);
        while !(*link).is_null() {
            let a = *link;
            let name = addr_of!((*a).name) as *const c_char;
            if (*a).initstate {
                if libc::strcmp(text((*a).value), text((*a).initialvalue)) != 0 {
                    Con_DPrintf(c"Cmd_RestoreInitState: Restoring alias %s\n".as_ptr(), name);
                    if !(*a).value.is_null() {
                        xrs_cvar_free((*a).value as _);
                    }
                    (*a).value = duplicate((*a).initialvalue);
                }
                link = addr_of_mut!((*a).next);
                continue;
            }
            Con_DPrintf(c"Cmd_RestoreInitState: Destroying alias %s\n".as_ptr(), name);
            *link = (*a).next;
            if !(*a).value.is_null() {
                xrs_cvar_free((*a).value as _);
            }
            xrs_cvar_free(a as _);
        }
    }
    xrs_cvar_restore_init_state(cvars);
}
