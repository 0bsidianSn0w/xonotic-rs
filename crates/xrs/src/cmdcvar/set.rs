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

//! Setting cvars: Cvar_Set and its relatives, the commands set, seta and unset, and the default values.

use super::cvar::{xrs_cvar_create, xrs_cvar_delete, xrs_cvar_format_value, xrs_cvar_store};
use super::engine::*;
use super::list::xrs_cvar_print_help;
use super::lookup::find;
use super::types::*;
use crate::sys::cvar_s;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_uint, c_void};
use core::ptr::null;

/// room for any float as text (the C had MAX_INPUTLINE)
const FLOAT_TEXT: usize = 64;

/// Z_strdup
///
/// # Safety
/// `s` is NUL-terminated.
pub(super) unsafe fn duplicate(s: *const c_char) -> *mut c_char {
    let n = bytes(s).len() + 1;
    let p = xrs_cvar_alloc(n) as *mut c_char;
    core::ptr::copy_nonoverlapping(s, p, n);
    p
}

/// the cvars of a list; the current one may be deleted, the next may not
struct Cvars(*mut cvar_s);
impl Iterator for Cvars {
    type Item = *mut cvar_s;
    #[inline]
    fn next(&mut self) -> Option<*mut cvar_s> {
        let var = self.0;
        if var.is_null() {
            return None;
        }
        // SAFETY: a cvar of the engine's list
        self.0 = unsafe { (*var).next };
        Some(var)
    }
}

/// Cvar_SetQuick_Internal
unsafe fn store(var: *mut cvar_s, value: *const c_char) {
    if xrs_cvar_store(var, value) {
        // tells players and progs
        xrs_cvar_changed(var);
    }
    // even if it is the same: it may have been out of bounds before
    Cvar_Callback(var);
}

/// Cvar_SetQuick
///
/// # Safety
/// `var` is null or a cvar, `value` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_set_quick(var: *mut cvar_s, value: *const c_char) {
    if var.is_null() {
        Con_Print(warn_text!("Cvar_SetQuick: var == NULL\n"));
        return;
    }
    if (*var).flags & (CF_REGISTERED | CF_ALLOCATED) == 0 {
        // its string isn't allocated
        Con_Printf(warn_text!("Warning: Cvar_SetQuick() cannot set unregistered cvar \"%s\"\n"), (*var).name);
        return;
    }
    if developer_extra.integer != 0 {
        Con_DPrintf(c"Cvar_SetQuick({\"%s\", \"%s\", %i, \"%s\"}, \"%s\");\n".as_ptr(), (*var).name, (*var).string, (*var).flags, (*var).defstring, value);
    }
    store(var, value);
}

/// Cvar_Set
///
/// # Safety
/// `cvars` is the engine's, the strings NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_set(cvars: *mut CvarState, name: *const c_char, value: *const c_char) {
    let var = find(cvars, name, !0);
    if var.is_null() {
        Con_Printf(warn_text!("Cvar_Set: variable %s not found\n"), name);
        return;
    }
    xrs_cvar_set_quick(var, value);
}

/// Cvar_SetValueQuick
///
/// # Safety
/// As `xrs_cvar_set_quick`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_set_value_quick(var: *mut cvar_s, value: f32) {
    let mut text = [0 as c_char; FLOAT_TEXT];
    xrs_cvar_format_value(text.as_mut_ptr(), FLOAT_TEXT, value);
    xrs_cvar_set_quick(var, text.as_ptr());
}

/// Cvar_SetValue
///
/// # Safety
/// As `xrs_cvar_set`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_set_value(cvars: *mut CvarState, name: *const c_char, value: f32) {
    let mut text = [0 as c_char; FLOAT_TEXT];
    xrs_cvar_format_value(text.as_mut_ptr(), FLOAT_TEXT, value);
    xrs_cvar_set(cvars, name, text.as_ptr());
}

/// Cvar_Get: creates a cvar, or sets it if it exists. Null if the name isn't allowed.
///
/// # Safety
/// `cvars` and `cmd` are the engine's; the strings are NUL-terminated, `description` may be null.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_get(cvars: *mut CvarState, cmd: *const CmdState, name: *const c_char, value: *const c_char, flags: c_uint, description: *const c_char) -> *mut cvar_s {
    if developer_extra.integer != 0 {
        Con_DPrintf(c"Cvar_Get(\"%s\", \"%s\", %i);\n".as_ptr(), name, value, flags);
    }
    let var = find(cvars, name, !0);
    if var.is_null() {
        return xrs_cvar_create(cvars, cmd, name, value, flags, description);
    }
    (*var).flags |= flags;
    store(var, value);
    if !description.is_null() && (*var).flags & CF_ALLOCATED != 0 {
        let old = (*var).description;
        (*var).description = if *description != 0 { duplicate(description) } else { cvar_dummy_description };
        if old != cvar_dummy_description {
            xrs_cvar_free(old as *mut c_void);
        }
    }
    var
}

/// Cvar_Readonly: says so if the player can't change the cvar
///
/// # Safety
/// `var` is a cvar, `command` null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_readonly(var: *const cvar_s, command: *const c_char) -> bool {
    if (*var).flags & CF_READONLY == 0 {
        return false;
    }
    Con_Print(c"^3".as_ptr());
    if !command.is_null() {
        Con_Printf(c"%s: ".as_ptr(), command);
    }
    Con_Printf(c"%s is read-only\n".as_ptr(), (*var).name);
    true
}

/// Cvar_Command: the name of a cvar as a command prints it, with an argument sets it. False if there is no such cvar.
///
/// # Safety
/// `cmd` is an interpreter of the engine with a command in it.
pub(super) unsafe fn command(cmd: *mut CmdState) -> bool {
    let (name, value) = ((*cmd).argv(0), (*cmd).argv(1));
    let var = find((*cmd).cvars, name, (*cmd).cvars_flagsmask);
    if var.is_null() {
        return false;
    }
    if (*cmd).argc == 1 {
        xrs_cvar_print_help(var, name, true);
        return true;
    }
    let verbose = developer_extra.integer != 0;
    if verbose {
        Con_DPrint(c"Cvar_Command: ".as_ptr());
    }
    if !xrs_cvar_readonly(var, null()) {
        xrs_cvar_set_quick(var, value);
        if developer_extra.integer != 0 {
            Con_DPrint(c"\n".as_ptr());
        }
    }
    true
}

/// Cvar_Command
///
/// # Safety
/// `cmd` is an interpreter of the engine with a command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_command(cmd: *mut CmdState) -> bool {
    command(cmd)
}

/// Cvar_Set_f, and with `archive` Cvar_SetA_f: creates or changes a cvar, which seta puts into the config file
///
/// # Safety
/// `cmd` and `local` are interpreters of the engine, `cmd` with the command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_set_f(cmd: *mut CmdState, local: *const CmdState, archive: bool) {
    let c = &*cmd;
    if c.argc < 3 {
        if archive {
            Con_Printf(c"SetA: wrong number of parameters, usage: seta <variablename> <value> [<description>]\n".as_ptr());
        } else {
            Con_Printf(c"Set: wrong number of parameters, usage: set <variablename> <value> [<description>]\n".as_ptr());
        }
        return;
    }
    let (name, value) = (c.argv(1), c.argv(2));
    let description = if c.argc > 3 { c.argv(3) } else { null() };
    let (cvars, flags) = (c.cvars, c.cvars_flagsmask | if archive { CF_ARCHIVE } else { 0 });
    let var = find(cvars, name, !0);
    if !var.is_null() && xrs_cvar_readonly(var, if archive { c"SetA" } else { c"Set" }.as_ptr()) {
        return;
    }
    if developer_extra.integer != 0 {
        Con_DPrint(if archive { c"SetA: " } else { c"Set: " }.as_ptr());
    }
    xrs_cvar_get(cvars, local, name, value, flags, description);
}

/// Cvar_Del_f: the command unset
///
/// # Safety
/// `cmd` is an interpreter of the engine with the command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_del_f(cmd: *const CmdState) {
    let cmd = &*cmd;
    if cmd.argc < 2 {
        Con_Printf(c"%s: wrong number of parameters, usage: unset <variablename1> [<variablename2> ...]\n".as_ptr(), cmd.argv(0));
        return;
    }
    for i in 1..cmd.argc as usize {
        xrs_cvar_delete(cmd.cvars, cmd.argv(i), cmd.argv(0));
    }
}

/// Cvar_UnlockDefaults
///
/// # Safety
/// `cvars` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_unlock_defaults(cvars: *mut CvarState) {
    for var in Cvars((*cvars).vars) {
        (*var).flags &= !CF_DEFAULTSET;
    }
}

/// Cvar_LockDefaults_f: the values of now become the defaults of all cvars that have none yet
///
/// # Safety
/// `cvars` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_lock_defaults(cvars: *mut CvarState) {
    for var in Cvars((*cvars).vars) {
        if (*var).flags & CF_DEFAULTSET != 0 {
            continue;
        }
        (*var).flags |= CF_DEFAULTSET;
        // most have it already
        if libc::strcmp((*var).defstring, (*var).string) != 0 {
            xrs_cvar_free((*var).defstring as *mut c_void);
            (*var).defstring = duplicate((*var).string);
        }
    }
}

/// Cvar_SaveInitState
///
/// # Safety
/// `cvars` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_save_init_state(cvars: *mut CvarState) {
    for var in Cvars((*cvars).vars) {
        if (*var).flags & (CF_PERSISTENT | CF_READONLY) == 0 {
            (*var).initstring = duplicate((*var).string);
        }
    }
}

/// Cvar_RestoreInitState: the values of xrs_cvar_save_init_state; cvars that weren't there then are deleted, or get
/// their default if they can't be. The defaults stay, but aren't locked.
///
/// # Safety
/// `cvars` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_restore_init_state(cvars: *mut CvarState) {
    for var in Cvars((*cvars).vars) {
        if !(*var).initstring.is_null() {
            Con_DPrintf(c"Cvar_RestoreInitState: Restoring cvar \"%s\"\n".as_ptr(), (*var).name);
            xrs_cvar_set_quick(var, (*var).initstring);
            (*var).flags &= !CF_DEFAULTSET;
        } else if (*var).flags & (CF_PERSISTENT | CF_READONLY) == 0 {
            Con_DPrintf(c"Cvar_RestoreInitState: cvar \"%s\"".as_ptr(), (*var).name);
            if xrs_cvar_delete(cvars, (*var).name, null()) {
                Con_DPrint(c"deleted.\n".as_ptr());
            } else {
                Con_DPrint(c"reset.\n".as_ptr());
                xrs_cvar_set_quick(var, (*var).defstring);
            }
        }
    }
}

/// Cvar_ResetToDefaults_*: sets the cvars to their defaults; `which` is 0 for all, 1 for those that aren't in the
/// config file, 2 for those that are
///
/// # Safety
/// `cvars` is the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_reset_to_defaults(cvars: *mut CvarState, which: c_int) {
    let mask = CF_PERSISTENT | CF_READONLY | if which == 0 { 0 } else { CF_ARCHIVE };
    let wanted = if which == 2 { CF_ARCHIVE } else { 0 };
    let mut var = (*cvars).vars;
    while !var.is_null() {
        if (*var).flags & mask == wanted {
            xrs_cvar_set_quick(var, (*var).defstring);
        }
        // now, not before: what watches the cvar may have changed the list
        var = (*var).next;
    }
}
