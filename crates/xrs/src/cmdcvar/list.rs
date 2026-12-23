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

//! The commands that list what there is: cvarlist, cmdlist, apropos.

use super::engine::{dpsnprintf, libc::strcmp, Con_Print, Con_Printf};
use super::types::{CmdState, Function, CF_PRIVATE};
use crate::fsys::pattern::xrs_matchpattern_with_separator;
use crate::sys::cvar_s;
use crate::vmstr::{bytes, find_either};
use core::ffi::{c_char, c_int};
use core::ptr::{addr_of, null};

/// Cvar_PrintHelp
pub(super) unsafe fn print_help(var: &cvar_s, name: *const c_char, full: bool) {
    // aliases are purple, cvars are yellow
    if strcmp(var.name, name) != 0 {
        Con_Printf(c"^6%s^7 (alias of ^3%s^7)".as_ptr(), name, var.name);
    } else {
        Con_Printf(c"^3%s^7".as_ptr(), name);
    }
    let value = if var.flags & CF_PRIVATE != 0 { c"********".as_ptr() } else { var.string };
    Con_Printf(c" is \"%s^7\" [\"%s^7\"]".as_ptr(), value, var.defstring);
    if full {
        Con_Printf(c" %s".as_ptr(), var.description);
    }
    Con_Print(c"\n".as_ptr());
}

/// Cvar_PrintHelp
///
/// # Safety
/// `var` is a registered cvar, `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_print_help(var: *const cvar_s, name: *const c_char, full: bool) {
    print_help(&*var, name, full);
}

/// contains * or ?
unsafe fn is_pattern(s: *const c_char) -> bool {
    find_either(bytes(s), b'*', b'?').is_some()
}

/// matchpattern_with_separator without separators
unsafe fn matches(text: *const c_char, pattern: *const c_char, caseinsensitive: bool) -> bool {
    xrs_matchpattern_with_separator(text, pattern, caseinsensitive, c"".as_ptr(), false)
}

fn plural(count: c_int) -> *const c_char {
    if count > 1 { c"s" } else { c"" }.as_ptr()
}

/// the names of a cvar's aliases
unsafe fn aliases(var: &cvar_s) -> impl Iterator<Item = *const c_char> {
    let mut p = var.aliases;
    core::iter::from_fn(move || {
        if p.is_null() || (*p).is_null() {
            return None;
        }
        p = p.add(1);
        Some(*p.sub(1) as *const c_char)
    })
}

/// Cvar_List_f
///
/// # Safety
/// `cmd` is an interpreter of the engine with a command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_list(cmd: *const CmdState) {
    let cmd = &*cmd;
    let mut buf = [0 as c_char; 1024];
    let arg = cmd.argv(1);
    let ispattern = cmd.argc > 1 && is_pattern(arg);
    let pattern = if ispattern {
        arg
    } else {
        dpsnprintf(buf.as_mut_ptr(), buf.len(), c"%s*".as_ptr(), if cmd.argc > 1 { arg } else { c"".as_ptr() });
        buf.as_ptr()
    };

    let mut count: c_int = 0;
    let mut p = (*cmd.cvars).vars;
    while !p.is_null() {
        let var = &*p;
        for name in core::iter::once(var.name).chain(aliases(var)) {
            if matches(name, pattern, false) {
                print_help(var, name, true);
                count += 1;
            }
        }
        p = var.next;
    }

    if cmd.argc <= 1 {
        Con_Printf(c"%i cvar(s)\n".as_ptr(), count);
    } else if ispattern {
        Con_Printf(c"%i cvar%s matching \"%s\"\n".as_ptr(), count, plural(count), pattern);
    } else {
        Con_Printf(c"%i cvar%s beginning with \"%s\"\n".as_ptr(), count, plural(count), arg);
    }
}

/// all commands: those of QuakeC, then the engine's
unsafe fn each_function(cmd: &CmdState, mut f: impl FnMut(&Function)) {
    for list in [(*cmd.userdefined).qc_functions, cmd.engine_functions] {
        let mut func = list;
        while !func.is_null() {
            f(&*func);
            func = (*func).next;
        }
    }
}

/// Cmd_List_f
///
/// # Safety
/// `cmd` is an interpreter of the engine with a command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_list(cmd: *const CmdState) {
    let cmd = &*cmd;
    let partial = if cmd.argc > 1 { cmd.argv(1) } else { null() };
    let prefix = if partial.is_null() { &[][..] } else { bytes(partial) };
    let ispattern = !partial.is_null() && is_pattern(partial);
    // unlike completion, this minds the case
    let starts_with = |name: *const c_char| prefix.iter().enumerate().all(|(i, c)| *c == *(name as *const u8).add(i));

    let mut count: c_int = 0;
    each_function(cmd, |func| {
        if if ispattern { matches(func.name, partial, false) } else { starts_with(func.name) } {
            Con_Printf(c"%s : %s\n".as_ptr(), func.name, func.description);
            count += 1;
        }
    });

    if prefix.is_empty() {
        Con_Printf(c"%i Command%s\n\n".as_ptr(), count, plural(count));
    } else if ispattern {
        Con_Printf(c"%i Command%s matching \"%s\"\n\n".as_ptr(), count, plural(count), partial);
    } else {
        Con_Printf(c"%i Command%s beginning with \"%s\"\n\n".as_ptr(), count, plural(count), partial);
    }
}

/// Cmd_Apropos_f
///
/// # Safety
/// `cmd` is an interpreter of the engine with a command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_apropos(cmd: *const CmdState) {
    let cmd = &*cmd;
    if cmd.argc <= 1 {
        Con_Printf(c"usage: %s <string>\n".as_ptr(), cmd.argv(0));
        return;
    }
    let mut buf = [0 as c_char; 1024];
    let mut pattern = cmd.args;
    if !is_pattern(pattern) {
        dpsnprintf(buf.as_mut_ptr(), buf.len(), c"*%s*".as_ptr(), pattern);
        pattern = buf.as_ptr();
    }

    let mut count: c_int = 0;
    let mut p = (*cmd.cvars).vars;
    while !p.is_null() {
        let var = &*p;
        if matches(var.name, pattern, true) || matches(var.description, pattern, true) {
            Con_Printf(c"cvar ".as_ptr());
            print_help(var, var.name, true);
            count += 1;
        }
        for name in aliases(var) {
            if matches(name, pattern, true) {
                Con_Printf(c"cvar ".as_ptr());
                print_help(var, name, true);
                count += 1;
            }
        }
        p = var.next;
    }
    each_function(cmd, |func| {
        if matches(func.name, pattern, true) || matches(func.description, pattern, true) {
            Con_Printf(c"command ^2%s^7: %s\n".as_ptr(), func.name, func.description);
            count += 1;
        }
    });
    let mut p = (*cmd.userdefined).alias;
    while !p.is_null() {
        let name = addr_of!((*p).name) as *const c_char;
        // The value ends with a line end, which wildcards don't match when it is a separator. It is printed, too.
        if matches(name, pattern, true) || xrs_matchpattern_with_separator((*p).value, pattern, true, c"\n".as_ptr(), false) {
            Con_Printf(c"alias ^5%s^7: %s".as_ptr(), name, (*p).value);
            count += 1;
        }
        p = (*p).next;
    }
    Con_Printf(c"%i result%s\n\n".as_ptr(), count, plural(count));
}
