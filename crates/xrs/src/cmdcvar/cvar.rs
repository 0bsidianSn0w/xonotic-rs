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

//! Creating, changing and deleting cvars.

use super::engine::*;
use super::find::command_exists;
use super::lookup;
use super::types::*;
use crate::cltrace::c_int as int;
use crate::sys::cvar_s;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_uint, c_void};
use core::mem::size_of;
use core::ptr::{null, null_mut};

/// Z_strdup
///
/// # Safety
/// `s` is NUL-terminated.
unsafe fn duplicate(s: *const c_char) -> *mut c_char {
    let n = bytes(s).len() + 1;
    let p = xrs_cvar_alloc(n) as *mut c_char;
    core::ptr::copy_nonoverlapping(s, p, n);
    p
}

/// the numbers that belong to the string
unsafe fn parse(var: &mut cvar_s) {
    var.value = libc::atof(var.string) as f32;
    var.integer = int(var.value);
}

/// what a new cvar starts with, besides its name, strings, flags and description
unsafe fn init(var: &mut cvar_s) {
    parse(var);
    var.aliases = null_mut();
    var.aliases_size = 0;
    var.initstring = null();
    // not an autocvar
    var.globaldefindex = [-1; 3];
}

/// The first half of Cvar_SetQuick_Internal: stores a new value. False if it is the one the cvar has.
///
/// # Safety
/// `var` is a registered cvar, `value` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_store(var: *mut cvar_s, value: *const c_char) -> bool {
    let var = &mut *var;
    if libc::strcmp(var.string, value) == 0 {
        return false;
    }
    let len = bytes(value).len();
    if bytes(var.string).len() == len {
        core::ptr::copy_nonoverlapping(value, var.string as *mut c_char, len);
    } else {
        // the old string goes last: the value may be a part of it
        let new = duplicate(value);
        xrs_cvar_free(var.string as *mut c_void);
        var.string = new;
    }
    parse(var);
    true
}

/// the text Cvar_SetValue and Cvar_SetValueQuick set: whole numbers without decimals, others with six
///
/// # Safety
/// `out` has room for `size` bytes, at least 16.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_format_value(out: *mut c_char, size: usize, value: f32) {
    let whole = int(value);
    if whole as f32 == value {
        crate::vmstr::number::integer(out, size, whole < 0, whole.unsigned_abs() as u64, None, 0, false, false);
    } else {
        dpsnprintf(out, size, c"%f".as_ptr(), value as f64);
    }
}

/// the value of a vector autocvar: up to three numbers, missing ones are 0
///
/// # Safety
/// `s` is NUL-terminated, `out` has room for three floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_parse_vector(mut s: *const c_char, out: *mut f32) {
    let white = |c: c_char| matches!(c as u8, b' ' | b'\t' | b'\r' | b'\n');
    let mut v = [0f32; 3];
    for x in &mut v {
        while white(*s) {
            s = s.add(1);
        }
        if *s == 0 {
            break;
        }
        *x = libc::atof(s) as f32;
        while *s != 0 && !white(*s) {
            s = s.add(1);
        }
    }
    *(out as *mut [f32; 3]) = v;
}

/// Cvar_RegisterVirtual, for a cvar this interpreter may have: another name for it
///
/// # Safety
/// `cvars` and `cmd` are the engine's, `var` a registered cvar, `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_register_virtual(cvars: *mut CvarState, cmd: *const CmdState, var: *mut cvar_s, name: *const c_char) {
    if *name == 0 {
        Con_Printf(warn_text!("Cvar_RegisterVirtual: invalid virtual cvar name\n"));
        return;
    }
    if command_exists(&*cmd, name) {
        Con_Printf(warn_text!("Cvar_RegisterVirtual: %s is a command\n"), name);
        return;
    }
    // no flags are asked for, so this never finds one: a name that is taken already now belongs to this cvar
    if !lookup::find(cvars, name, 0).is_null() {
        Con_Printf(warn_text!("Cvar_RegisterVirtual: %s is a cvar\n"), name);
        return;
    }
    let var = &mut *var;
    let n = var.aliases_size as usize;
    // room for one more and a null at the end, which the zeroed memory provides
    var.aliases = xrs_cvar_realloc(var.aliases as *mut c_void, size_of::<*mut c_char>() * (n + 2)) as *mut *mut c_char;
    *var.aliases.add(n) = duplicate(name);
    var.aliases_size += 1;
    lookup::link_name(cvars, name, var);
}

/// Cvar_RegisterVariable, for a cvar this interpreter may have
///
/// # Safety
/// `cvars` and `cmd` are the engine's, `variable` is a static cvar that isn't registered.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_register(cvars: *mut CvarState, cmd: *const CmdState, variable: *mut cvar_s) {
    let var = &mut *variable;
    let existing = lookup::find_link(cvars, var.name, !0);
    if !existing.is_null() {
        let node = *existing;
        let old = (*node).cvar;
        if (*old).flags & CF_ALLOCATED == 0 {
            Con_DPrintf(c"Can't register variable %s, already defined\n".as_ptr(), var.name);
            return;
        }
        if developer_extra.integer != 0 {
            Con_DPrintf(c"...  replacing existing allocated cvar {\"%s\", \"%s\", %i}\n".as_ptr(), (*old).name, (*old).string, (*old).flags);
        }
        // The engine uses its own cvars directly, so they replace allocated ones, and take over the value and whether
        // it is an autocvar.
        var.flags &= !CF_ALLOCATED;
        var.string = (*old).string;
        var.defstring = (*old).defstring;
        parse(var);
        var.globaldefindex = (*old).globaldefindex;
        var.globaldefindex_stringno = (*old).globaldefindex_stringno;
        var.next = (*old).next;
        if (*cvars).vars == old {
            (*cvars).vars = variable;
        } else {
            let mut current = (*cvars).vars;
            while (*current).next != old {
                current = (*current).next;
            }
            (*current).next = variable;
        }
        // (the C forgot this)
        (*node).cvar = variable;
        lookup::forget(old);
        // the strings have a new owner
        xrs_cvar_free((*old).name as *mut c_void);
        xrs_cvar_free(old as *mut c_void);
        return;
    }
    if command_exists(&*cmd, var.name) {
        Con_Printf(warn_text!("Cvar_RegisterVariable: %s is a command\n"), var.name);
        return;
    }
    // copies, because setting the cvar frees them
    var.name = duplicate(var.name);
    var.string = duplicate(var.string);
    var.defstring = duplicate(var.string);
    init(var);
    // from now on Cvar_SetQuick may be used
    var.flags |= CF_REGISTERED;
    lookup::link(cvars, variable);
}

/// Cvar_Get for a cvar that doesn't exist: allocates it. Null if the name isn't allowed.
///
/// # Safety
/// `cvars` and `cmd` are the engine's; the strings are NUL-terminated, `description` may be null.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_create(cvars: *mut CvarState, cmd: *const CmdState, name: *const c_char, value: *const c_char, flags: c_uint, description: *const c_char) -> *mut cvar_s {
    if *name == 0 {
        Con_Printf(warn_text!("Cvar_Get: invalid variable name\n"));
        return null_mut();
    }
    if command_exists(&*cmd, name) {
        Con_Printf(warn_text!("Cvar_Get: %s is a command\n"), name);
        return null_mut();
    }
    let p = xrs_cvar_alloc(size_of::<cvar_s>()) as *mut cvar_s;
    let var = &mut *p;
    var.flags = flags | CF_ALLOCATED;
    var.name = duplicate(name);
    var.string = duplicate(value);
    var.defstring = duplicate(value);
    init(var);
    // VM_cvar_type compares with this pointer
    var.description = if description.is_null() || *description == 0 { cvar_dummy_description } else { duplicate(description) };
    lookup::link(cvars, p);
    p
}

/// Cvar_Delete. Says why it can't unless `callername` is null.
///
/// # Safety
/// `cvars` is the engine's, the strings NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_delete(cvars: *mut CvarState, name: *const c_char, callername: *const c_char) -> bool {
    let quiet = callername.is_null();
    let link = lookup::find_link(cvars, name, !0);
    if link.is_null() {
        if !quiet {
            Con_Printf(c"%s: cvar \"%s\" is not defined.\n".as_ptr(), callername, name);
        }
        return false;
    }
    let node = *link;
    let p = (*node).cvar;
    let var = &mut *p;
    if var.flags & CF_ALLOCATED == 0 {
        if !quiet {
            Con_Printf(warn_text!("%s: engine cvar \"%s\" cannot be deleted!\n"), callername, var.name);
        }
        return false;
    }
    let progs = xrs_cvar_isautocvar(p);
    if !progs.is_null() {
        if !quiet {
            Con_Printf(warn_text!("%s: unable to delete cvar \"%s\", it is an autocvar used by running %s progs!\n"), callername, var.name, progs);
        }
        return false;
    }

    if (*cvars).vars == p {
        (*cvars).vars = var.next;
    } else {
        let mut prev = (*cvars).vars;
        while (*prev).next != p {
            prev = (*prev).next;
        }
        (*prev).next = var.next;
    }
    lookup::forget(p);
    if var.description != cvar_dummy_description {
        xrs_cvar_free(var.description as *mut c_void);
    }
    xrs_cvar_free(var.name as *mut c_void);
    xrs_cvar_free(var.string as *mut c_void);
    xrs_cvar_free(var.defstring as *mut c_void);
    xrs_cvar_free(p as *mut c_void);
    *link = (*node).next;
    xrs_cvar_free(node as *mut c_void);
    true
}
