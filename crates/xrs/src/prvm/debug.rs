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

//! Break- and watchpoints: what the console commands ask for, kept while programs come and go, and what happens when
//! the interpreter (the variant for this in prvm_execprogram.h) meets one.

use super::engine::*;
use super::trace::xrs_prvm_printstate;
use crate::progs::find::{xrs_progs_findfield, xrs_progs_findfunction, xrs_progs_findglobal};
use crate::progs::types::strlcpy;
use crate::progs::value::xrs_progs_uglyvaluestring;
use core::cell::UnsafeCell;
use core::ffi::{c_char, c_int};

type Name = [c_char; 256];

/// debug_data_t; an empty name is no break- or watchpoint
#[derive(Clone, Copy)]
struct Wanted {
    /// a function, or the number of a statement
    break_statement: Name,
    watch_global: Name,
    watch_edict: c_int,
    watch_field: Name,
}
struct All(UnsafeCell<[Wanted; PROGRAMS]>);
// SAFETY: only the engine's main thread runs console commands and loads programs
unsafe impl Sync for All {}
static WANTED: All = All(UnsafeCell::new([Wanted { break_statement: [0; 256], watch_global: [0; 256], watch_edict: 0, watch_field: [0; 256] }; PROGRAMS]));

pub enum Point {
    Break,
    Global,
    Field(c_int),
}

/// sets a break- or watchpoint of a program to a name, which may be empty
pub unsafe fn set(prog: *mut Prog, point: Point, name: *const c_char) {
    let wanted = WANTED.0.get().cast::<Wanted>().add(index_of(prog));
    let to = match point {
        Point::Break => &raw mut (*wanted).break_statement,
        Point::Global => &raw mut (*wanted).watch_global,
        Point::Field(edict) => {
            (*wanted).watch_edict = edict;
            &raw mut (*wanted).watch_field
        }
    };
    strlcpy(c"PRVM_Breakpoint_f", line!(), to.cast(), name, size_of::<Name>());
    xrs_prvm_updatebreakpoints(prog);
}

/// clears one
pub unsafe fn clear(prog: *mut Prog, point: Point) {
    let wanted = WANTED.0.get().cast::<Wanted>().add(index_of(prog));
    match point {
        Point::Break => (*wanted).break_statement[0] = 0,
        Point::Global => (*wanted).watch_global[0] = 0,
        Point::Field(_) => (*wanted).watch_field[0] = 0,
    }
    xrs_prvm_updatebreakpoints(prog);
}

/// words of a value that watchpoints compare
fn watched_words(ty: u32) -> usize {
    if ty & !DEF_SAVEGLOBAL == EV_VECTOR {
        3
    } else {
        1
    }
}

/// PRVM_UpdateBreakpoints: finds what is asked for in a program
///
/// # Safety
/// `prog` is one of prvm_prog_list.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_updatebreakpoints(prog: *mut Prog) {
    if !(*prog).loaded {
        return;
    }
    let wanted = WANTED.0.get().cast::<Wanted>().add(index_of(prog));
    let progname = (*prog).name;

    let name = (&raw const (*wanted).break_statement).cast::<c_char>();
    if *name == 0 {
        (*prog).break_statement = -1;
    } else {
        if (*name as u8).is_ascii_digit() {
            (*prog).break_statement = atoi(name);
            (*prog).break_stack_index = 0;
        } else {
            let func = xrs_progs_findfunction(prog, name);
            if func.is_null() {
                say!(c"%s progs: no function or statement named %s to break on!\n", progname, name);
                (*prog).break_statement = -1;
            } else {
                (*prog).break_statement = (*func).first_statement;
                (*prog).break_stack_index = 1;
            }
        }
        if (*prog).break_statement >= -1 {
            say!(c"%s progs: breakpoint is at statement %d\n", progname, (*prog).break_statement);
        }
    }

    // (a def may have a type etype_t doesn't know)
    let ty = (&raw mut (*prog).watch_global_type).cast::<u32>();
    let name = (&raw const (*wanted).watch_global).cast::<c_char>();
    if *name == 0 {
        *ty = EV_VOID;
    } else {
        let def = xrs_progs_findglobal(prog, name);
        if def.is_null() {
            say!(c"%s progs: no global named '%s' to watch!\n", progname, name);
            *ty = EV_VOID;
        } else {
            (*prog).watch_global = (*def).ofs as c_int;
            *ty = (*def).type_;
            let val = (*prog).globals.ip.add((*def).ofs as usize);
            core::ptr::copy_nonoverlapping(val, (&raw mut (*prog).watch_global_value).cast(), watched_words(*ty));
        }
        if *ty != EV_VOID {
            say!(c"%s progs: global watchpoint is at global index %d\n", progname, (*prog).watch_global);
        }
    }

    let ty = (&raw mut (*prog).watch_field_type).cast::<u32>();
    let name = (&raw const (*wanted).watch_field).cast::<c_char>();
    if *name == 0 {
        *ty = EV_VOID;
    } else {
        let def = xrs_progs_findfield(prog, name);
        if def.is_null() {
            say!(c"%s progs: no field named '%s' to watch!\n", progname, name);
            *ty = EV_VOID;
        } else {
            (*prog).watch_edict = (*wanted).watch_edict;
            (*prog).watch_field = (*def).ofs as c_int;
            *ty = (*def).type_;
            let to = (&raw mut (*prog).watch_edictfield_value).cast::<c_int>();
            if (*prog).watch_edict < (*prog).num_edicts {
                let ed = edict_num(prog, (*prog).watch_edict);
                core::ptr::copy_nonoverlapping((*ed).fields.ip.add((*def).ofs as usize), to, watched_words(*ty));
            } else {
                core::ptr::write_bytes(to, 0, watched_words(*ty));
            }
        }
        // (the C compares the entity with ev_void, not the type)
        if (*prog).watch_edict != 0 {
            say!(c"%s progs: edict field watchpoint is at edict %d field index %d\n", progname, (*prog).watch_edict, (*prog).watch_field);
        }
    }
}

/// PRVM_Breakpoint
///
/// # Safety
/// `prog` is a loaded program, `reason` terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_breakpoint(prog: *mut Prog, stack_index: c_int, reason: *const c_char) {
    say!(c"PRVM_Breakpoint: %s\n", reason);
    xrs_prvm_printstate(prog, stack_index);
    if (*env().breakpointdump).integer != 0 {
        let mut name = Buf::<1024>::new();
        print_to!(name, c"breakpoint-%s.dmp", (*prog).name);
        (env().savegame)(prog, name.ptr());
    }
}

/// PRVM_Watchpoint: has a watched value changed? `old` becomes `new`.
///
/// # Safety
/// `prog` is a loaded program, `old` and `new` are values of this type, `what` is terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_watchpoint(prog: *mut Prog, stack_index: c_int, what: *const c_char, ty: u32, old: *mut c_int, new: *const c_int) {
    let words = watched_words(ty);
    if (0..words).all(|i| *old.add(i) == *new.add(i)) {
        return;
    }
    let (mut from, mut to, mut line) = (Buf::<128>::new(), Buf::<128>::new(), Buf::<1024>::new());
    xrs_progs_uglyvaluestring(prog, ty, old, from.ptr(), from.size());
    xrs_progs_uglyvaluestring(prog, ty, new, to.ptr(), to.size());
    print_to!(line, c"%s: %s -> %s", what, from.ptr(), to.ptr());
    xrs_prvm_breakpoint(prog, stack_index, line.ptr());
    core::ptr::copy_nonoverlapping(new, old, words);
}
