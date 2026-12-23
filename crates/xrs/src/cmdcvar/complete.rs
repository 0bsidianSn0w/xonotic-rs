// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.c and engine/cvar.c of DarkPlaces; the original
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

//! Tab completion: the names of commands, aliases and cvars that start with what was typed, ignoring case, in the
//! order of their lists. For each kind: the first match, the number of matches, a list of them, and printing them.

use super::engine::{xrs_cvar_alloc_list, Con_Printf};
use super::list::print_help;
use super::types::{Alias, CmdState, CvarState, Function};
use crate::sys::cvar_s;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_uint};
use core::mem::size_of;
use core::ptr::{addr_of, null};

/// strncasecmp(partial, name, strlen(partial)) == 0
#[inline]
unsafe fn starts_with(name: *const c_char, partial: &[u8]) -> bool {
    // a shorter name differs at its terminator, so this never reads past it
    partial.iter().enumerate().all(|(i, c)| c.eq_ignore_ascii_case(&*(name as *const u8).add(i)))
}

unsafe fn each_function(cmd: &CmdState, partial: &[u8], mut f: impl FnMut(&Function)) {
    for list in [(*cmd.userdefined).qc_functions, cmd.engine_functions] {
        let mut func = list;
        while !func.is_null() {
            if starts_with((*func).name, partial) {
                f(&*func);
            }
            func = (*func).next;
        }
    }
}

unsafe fn each_alias(cmd: &CmdState, partial: &[u8], mut f: impl FnMut(*const c_char, &Alias)) {
    let mut alias = (*cmd.userdefined).alias;
    while !alias.is_null() {
        let name = addr_of!((*alias).name) as *const c_char;
        if starts_with(name, partial) {
            f(name, &*alias);
        }
        alias = (*alias).next;
    }
}

/// the matching cvars; those of which only aliases match with each of these
unsafe fn each_cvar(cvars: *const CvarState, partial: &[u8], neededflags: c_uint, mut f: impl FnMut(*const c_char, *mut cvar_s)) {
    let mut var = (*cvars).vars;
    while !var.is_null() {
        if (*var).flags & neededflags != 0 {
            if starts_with((*var).name, partial) {
                f((*var).name, var);
            } else if !(*var).aliases.is_null() {
                let mut alias = (*var).aliases;
                while !(*alias).is_null() {
                    if starts_with(*alias, partial) {
                        f(*alias, var);
                    }
                    alias = alias.add(1);
                }
            }
        }
        var = (*var).next;
    }
}

/// a null-terminated array of the names that `each` gives, from the temporary pool
unsafe fn build_list(count: c_int, each: impl FnOnce(&mut dyn FnMut(*const c_char))) -> *mut *const c_char {
    // one spare as in the C, all zero
    let list = xrs_cvar_alloc_list((count as usize + 2) * size_of::<*const c_char>()) as *mut *const c_char;
    let mut n = 0;
    // nothing for an empty partial name, whose count is 0 although everything matches
    each(&mut |name| {
        if n < count as usize {
            *list.add(n) = name;
            n += 1;
        }
    });
    list
}

/// Cmd_CompleteCommand
///
/// # Safety
/// `cmd` is an interpreter of the engine, `partial` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_complete_command(cmd: *const CmdState, partial: *const c_char) -> *const c_char {
    let partial = bytes(partial);
    if partial.is_empty() {
        return null();
    }
    for list in [(*(*cmd).userdefined).qc_functions, (*cmd).engine_functions] {
        let mut func = list;
        while !func.is_null() {
            if starts_with((*func).name, partial) {
                return (*func).name;
            }
            func = (*func).next;
        }
    }
    null()
}

/// Cmd_CompleteCountPossible
///
/// # Safety
/// As `xrs_cmd_complete_command`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_complete_count(cmd: *const CmdState, partial: *const c_char) -> c_int {
    let partial = bytes(partial);
    let mut n = 0;
    if !partial.is_empty() {
        each_function(&*cmd, partial, |_| n += 1);
    }
    n
}

/// Cmd_CompleteBuildList
///
/// # Safety
/// As `xrs_cmd_complete_command`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_complete_list(cmd: *const CmdState, partial: *const c_char) -> *mut *const c_char {
    build_list(xrs_cmd_complete_count(cmd, partial), |add| each_function(&*cmd, bytes(partial), |f| add(f.name)))
}

/// Cmd_CompleteCommandPrint
///
/// # Safety
/// As `xrs_cmd_complete_command`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_complete_print(cmd: *const CmdState, partial: *const c_char) {
    each_function(&*cmd, bytes(partial), |f| Con_Printf(c"^2%s^7: %s\n".as_ptr(), f.name, f.description));
}

/// Cmd_CompleteAlias
///
/// # Safety
/// As `xrs_cmd_complete_command`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_complete_alias(cmd: *const CmdState, partial: *const c_char) -> *const c_char {
    let mut first: *const c_char = null();
    if *partial != 0 {
        each_alias(&*cmd, bytes(partial), |name, _| {
            if first.is_null() {
                first = name;
            }
        });
    }
    first
}

/// Cmd_CompleteAliasCountPossible
///
/// # Safety
/// As `xrs_cmd_complete_command`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_complete_alias_count(cmd: *const CmdState, partial: *const c_char) -> c_int {
    let mut n = 0;
    if *partial != 0 {
        each_alias(&*cmd, bytes(partial), |_, _| n += 1);
    }
    n
}

/// Cmd_CompleteAliasBuildList
///
/// # Safety
/// As `xrs_cmd_complete_command`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_complete_alias_list(cmd: *const CmdState, partial: *const c_char) -> *mut *const c_char {
    build_list(xrs_cmd_complete_alias_count(cmd, partial), |add| each_alias(&*cmd, bytes(partial), |name, _| add(name)))
}

/// Cmd_CompleteAliasPrint
///
/// # Safety
/// As `xrs_cmd_complete_command`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_complete_alias_print(cmd: *const CmdState, partial: *const c_char) {
    each_alias(&*cmd, bytes(partial), |name, a| Con_Printf(c"^5%s^7: %s".as_ptr(), name, a.value));
}

/// Cvar_CompleteVariable (this one doesn't look at aliases)
///
/// # Safety
/// `cvars` is the engine's, `partial` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_complete_variable(cvars: *const CvarState, partial: *const c_char, neededflags: c_uint) -> *const c_char {
    let partial = bytes(partial);
    if partial.is_empty() {
        return null();
    }
    let mut var = (*cvars).vars;
    while !var.is_null() {
        if starts_with((*var).name, partial) && (*var).flags & neededflags != 0 {
            return (*var).name;
        }
        var = (*var).next;
    }
    null()
}

/// Cvar_CompleteCountPossible
///
/// # Safety
/// As `xrs_cvar_complete_variable`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_complete_count(cvars: *const CvarState, partial: *const c_char, neededflags: c_uint) -> c_int {
    let mut n = 0;
    if *partial != 0 {
        each_cvar(cvars, bytes(partial), neededflags, |_, _| n += 1);
    }
    n
}

/// Cvar_CompleteBuildList
///
/// # Safety
/// As `xrs_cvar_complete_variable`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_complete_list(cvars: *const CvarState, partial: *const c_char, neededflags: c_uint) -> *mut *const c_char {
    build_list(xrs_cvar_complete_count(cvars, partial, neededflags), |add| each_cvar(cvars, bytes(partial), neededflags, |name, _| add(name)))
}

/// Cvar_CompleteCvarPrint
///
/// # Safety
/// As `xrs_cvar_complete_variable`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_complete_print(cvars: *const CvarState, partial: *const c_char, neededflags: c_uint) {
    each_cvar(cvars, bytes(partial), neededflags, |name, var| print_help(&*var, name, true));
}
