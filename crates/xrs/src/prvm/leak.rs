// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_edict.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! prvm_leaktest: what a program still has when it ends and nothing refers to any more.

use super::engine::*;
use super::print::xrs_prvm_printedict;
use crate::progs::gc::{xrs_progs_leakedstrings, xrs_progs_markedicts};
use core::ffi::{c_char, c_int, c_void};
use core::ptr::null;

/// PRVM_IsEdictRelevant: does the entity do something without anything referring to it?
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_isedictrelevant(prog: *mut Prog, ed: *mut Edict) -> bool {
    let which = index_of(prog);
    // the world and clients, and what was made at the start
    if num_for(prog, ed) <= (*prog).reserved_edicts || (*ed).freetime <= (*prog).inittime {
        return true;
    }
    let special = match which {
        // blocks or is a trigger, or can be hurt
        SERVER => *field!(prog, ed, solid) != 0.0 || *field!(prog, ed, takedamage) != 0.0,
        // comes from the server
        CLIENT => *field!(prog, ed, entnum) != 0.0,
        // the menu's entities have no classes
        _ => return false,
    };
    special
        || *field!(prog, ed, modelindex) != 0.0
        || *field!(prog, ed, effects) != 0.0
        || *field!(prog, ed, think).cast::<c_int>() != 0 && *field!(prog, ed, nextthink) > 0.0
        || is_ignored(get_string(prog, *field!(prog, ed, classname).cast()))
}

/// is the class in prvm_leaktest_ignore_classnames?
unsafe fn is_ignored(class: *const c_char) -> bool {
    let list = (*env().leaktest_ignore_classnames).string;
    if *list == 0 {
        return false;
    }
    let (mut all, mut one) = (Buf::<1024>::new(), Buf::<1024>::new());
    print_to!(all, c" %s ", list);
    print_to!(one, c" %s ", class);
    let one = text(one.ptr());
    text(all.ptr()).windows(one.len()).any(|w| w == one)
}

/// prvm_stringbuffer_t
#[repr(C)]
struct StringBuffer {
    max_strings: c_int,
    num_strings: c_int,
    strings: *mut *mut c_char,
    origin: *const c_char,
    flags: u8,
}

/// PRVM_LeakTest
///
/// # Safety
/// `prog` is a loaded program with its entities.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_leaktest(prog: *mut Prog, follow_targetname: bool) {
    if !(*prog).leaktest_active {
        return;
    }
    let mut leaked = xrs_progs_leakedstrings(prog);

    let follow = follow_targetname && index_of(prog) == SERVER;
    let offsets = if follow { ((*prog).fieldoffsets.targetname, (*prog).fieldoffsets.target) } else { (-1, -1) };
    let mut bad = 0;
    if xrs_progs_markedicts(prog, offsets.0, offsets.1, &mut bad) != 0 {
        edict_num(prog, bad); // raises the error
    }
    for j in 0..(*prog).num_edicts {
        let ed = edict_num(prog, j);
        if (*ed).free {
            continue;
        }
        let private = (*ed).priv_.required;
        if (*private).mark == 0 && !(*private).allocation_origin.is_null() {
            say!(c"Unreferenced edict found!\n  Allocated at: %s\n", (*private).allocation_origin);
            xrs_prvm_printedict(prog, ed, null());
            say!(c"\n");
            leaked = true;
        }
        (*private).mark = 0;
    }

    let mut report = |text: &core::ffi::CStr, origin: *const c_char| {
        if !origin.is_null() {
            Con_Printf(text.as_ptr(), origin);
            leaked = true;
        }
    };
    let buffers = (&raw const (*prog).stringbuffersarray).cast::<c_void>();
    for i in 0..(env().array_range)(buffers) {
        let buffer = (env().array_record)(buffers, i) as *const StringBuffer;
        if !buffer.is_null() {
            report(c"Open string buffer handle found!\n  Allocated at: %s\n", (*buffer).origin);
        }
    }
    for i in 0..(*prog).openfiles.len() {
        if !(*prog).openfiles[i].is_null() {
            report(c"Open file handle found!\n  Allocated at: %s\n", (*prog).openfiles_origin[i]);
        }
    }
    for i in 0..(*prog).opensearches.len() {
        if !(*prog).opensearches[i].is_null() {
            report(c"Open search handle found!\n  Allocated at: %s\n", (*prog).opensearches_origin[i]);
        }
    }
    if !leaked {
        say!(c"Congratulations. No leaks found.\n");
    }
}
