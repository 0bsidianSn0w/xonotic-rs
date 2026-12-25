// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_edict.c and prvm_exec.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The table of what these modules use from the engine, and small helpers.

pub(super) use crate::cmdcvar::types::CmdState;
pub(super) use crate::progs::strings::get_string;
pub(super) use crate::progs::types::{atof, atoi, strlen, text, type_size, Cvar, Def, Edict, Function, Prog, DEF_SAVEGLOBAL, EV_FLOAT, EV_STRING, EV_VECTOR, EV_VOID, LINE};
pub(super) use crate::sys::{Con_DPrintf, Con_Printf};
use core::ffi::{c_char, c_int, c_uint, c_void};
use core::mem::MaybeUninit;

/// indices of prvm_prog_list
pub const SERVER: usize = 0;
pub const CLIENT: usize = 1;
pub const MENU: usize = 2;
pub const PROGRAMS: usize = 3;

/// xrs_prvm_env_t of prvm_edict.c
#[repr(C)]
pub struct Env {
    /// prvm_prog_list
    pub programs: *mut Prog,
    /// whether the engine has a menu program (CONFIG_MENU)
    pub has_menu: bool,
    /// prvm_badvalue: what fields and globals are that a program doesn't have
    pub badvalue: *mut f32,
    pub developer: *const Cvar,
    pub reuse_startuptime: *const Cvar,
    pub reuse_neverinsameframe: *const Cvar,
    pub leaktest_ignore_classnames: *const Cvar,
    pub breakpointdump: *const Cvar,
    pub errordump: *const Cvar,
    pub statementprofiling: *const Cvar,
    pub timeprofiling: *const Cvar,
    pub coverage: *const Cvar,
    /// host.realtime, sv.time
    pub realtime: *const f64,
    pub servertime: *const f64,
    pub tempmempool: *const *mut c_void,
    pub print: unsafe extern "C" fn(*const c_char),
    pub dirtytime: unsafe extern "C" fn() -> f64,
    pub link_edict: unsafe extern "C" fn(*mut Edict),
    pub findvar: unsafe extern "C" fn(*mut c_void, *const c_char, c_uint) -> *mut Cvar,
    pub getvar: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, c_uint, *const c_char) -> *mut Cvar,
    pub readonly: unsafe extern "C" fn(*mut Cvar, *const c_char) -> bool,
    pub loadfile: unsafe extern "C" fn(*const c_char, *mut c_void, bool, *mut i64) -> *mut u8,
    pub stripextension: unsafe extern "C" fn(*const c_char, *mut c_char, usize),
    pub savegame: unsafe extern "C" fn(*mut Prog, *const c_char),
    /// Mem_ExpandableArray_IndexRange, Mem_ExpandableArray_RecordAtIndex
    pub array_range: unsafe extern "C" fn(*const c_void) -> usize,
    pub array_record: unsafe extern "C" fn(*const c_void, usize) -> *mut c_void,
}

extern "C" {
    static xrs_prvm_env: Env;
}

#[inline(always)]
pub unsafe fn env() -> &'static Env {
    &*core::ptr::addr_of!(xrs_prvm_env)
}

/// the engine's snprintf and com_token
pub(super) unsafe fn progs_env() -> &'static crate::progs::types::Env {
    crate::progs::types::env()
}

#[inline(always)]
pub unsafe fn realtime() -> f64 {
    *env().realtime
}

/// a program of prvm_prog_list
#[inline(always)]
pub unsafe fn program(which: usize) -> *mut Prog {
    env().programs.add(which)
}

/// which program of prvm_prog_list it is
#[inline(always)]
pub unsafe fn index_of(prog: *const Prog) -> usize {
    prog.offset_from(env().programs) as usize
}

/// prog->error_cmd, which does not return
macro_rules! error {
    ($prog:expr, $text:literal $(, $arg:expr)*) => {
        match (*$prog).error_cmd {
            Some(f) => f($text.as_ptr() $(, $arg)*),
            None => std::process::abort(),
        }
    };
}
/// Con_Printf
macro_rules! say {
    ($text:literal $(, $arg:expr)*) => {
        Con_Printf($text.as_ptr() $(, $arg)*)
    };
}
/// Con_DPrintf
macro_rules! debug {
    ($text:literal $(, $arg:expr)*) => {
        Con_DPrintf($text.as_ptr() $(, $arg)*)
    };
}
/// calls one of the program's callbacks, which the engine always sets
macro_rules! callback {
    ($prog:expr, $name:ident $(, $arg:expr)*) => {
        match (*$prog).$name {
            Some(f) => f($prog $(, $arg)*),
            None => std::process::abort(),
        }
    };
}
/// dpsnprintf to a buffer
macro_rules! print_to {
    ($buf:expr, $text:literal $(, $arg:expr)*) => {
        (super::engine::progs_env().snprintf)($buf.ptr(), $buf.size(), $text.as_ptr() $(, $arg)*)
    };
}
pub(super) use {callback, debug, error, print_to, say};

/// a text buffer on the stack, not cleared
pub struct Buf<const N: usize>(MaybeUninit<[c_char; N]>);

impl<const N: usize> Buf<N> {
    pub fn new() -> Self {
        Buf(MaybeUninit::uninit())
    }
    pub fn ptr(&mut self) -> *mut c_char {
        self.0.as_mut_ptr() as *mut c_char
    }
    pub const fn size(&self) -> usize {
        N
    }
}

/// PRVM_EDICT_NUM
#[inline(always)]
pub unsafe fn edict_num(prog: *mut Prog, n: c_int) -> *mut Edict {
    if n as u32 >= (*prog).max_edicts as u32 {
        bad_edict(prog, n);
    }
    (*prog).edicts.add(n as usize)
}
#[cold]
unsafe fn bad_edict(prog: *mut Prog, n: c_int) -> ! {
    error!(prog, c"PRVM_EDICT_NUM: %s: bad number %i (called at %s:%i)", (*prog).name, n, c"prvm.rs".as_ptr(), line!())
}

// (qcvm.rs has these macros too, for the engine's calls into programs with all the fields it requires. Here a program
// can be any, or one that failed to load, so they check as the C's do.)
/// PRVM_EDICTFIELDVALUE, PRVM_GLOBALFIELDVALUE: the value at one of fieldoffsets or globaloffsets, which is negative
/// if the program doesn't have it
#[inline(always)]
pub unsafe fn value_at(values: *mut f32, ofs: c_int) -> *mut f32 {
    if ofs < 0 {
        return bad_offset();
    }
    values.add(ofs as usize)
}
#[cold]
unsafe fn bad_offset() -> *mut f32 {
    say!(c"Invalid fieldoffset at %s:%i\n", c"prvm.rs".as_ptr(), line!());
    env().badvalue
}
/// a pointer to a field of an entity by its name: `field!(prog, ed, origin)`
macro_rules! field {
    ($prog:expr, $ed:expr, $name:ident) => {
        super::engine::value_at((*$ed).fields.fp, (*$prog).fieldoffsets.$name)
    };
}
/// a pointer to a global by its name
macro_rules! global {
    ($prog:expr, $name:ident) => {
        super::engine::value_at((*$prog).globals.fp, (*$prog).globaloffsets.$name)
    };
}
pub(super) use {field, global};

/// PRVM_NUM_FOR_EDICT
#[inline(always)]
pub unsafe fn num_for(prog: *const Prog, ed: *const Edict) -> c_int {
    crate::qcvm::Vm(prog.cast_mut()).num_for(ed)
}

/// is it the name of a vector's component (_x, _y or _z)? These defs come with that of the vector.
pub fn is_component(name: &[u8]) -> bool {
    matches!(name, [.., b'_', b'x' | b'y' | b'z'])
}
