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

//! Types and helpers of the progs modules, and the table of what they use from the engine.

use crate::sys;
use core::ffi::{c_char, c_int, c_uint, c_void, CStr};

pub type Prog = sys::prvm_prog_s;
pub type Def = sys::mdef_t;
pub type Function = sys::mfunction_t;
pub type Edict = sys::prvm_edict_s;
pub type Cvar = sys::cvar_s;

pub const EV_VOID: u32 = 0;
pub const EV_STRING: u32 = 1;
pub const EV_FLOAT: u32 = 2;
pub const EV_VECTOR: u32 = 3;
pub const EV_ENTITY: u32 = 4;
pub const EV_FIELD: u32 = 5;
pub const EV_FUNCTION: u32 = 6;
pub const EV_POINTER: u32 = 7;
pub const DEF_SAVEGLOBAL: u32 = 1 << 15;

/// MAX_INPUTLINE
pub const LINE: usize = 16384;
/// PRVM_KNOWNSTRINGBASE: string numbers from here on are zone strings and engine strings
pub const KNOWNBASE: i32 = 0x4000_0000;
/// KNOWNSTRINGFLAG_*
pub const FLAG_ENGINE: u8 = 1;
pub const FLAG_GCMARK: u8 = 2;
pub const FLAG_GCPRUNE: u8 = 4;
/// words allocated behind the globals (RETURN copies three words from any global)
pub const GLOBALS_SLACK: usize = 2;

/// xrs_progs_env_t of prvm_edict.c
#[repr(C)]
pub struct Env {
    pub com_token: *mut c_char,
    pub com_token_len: *mut c_uint,
    pub developer_entityparsing: *const Cvar,
    pub developer_insane: *const Cvar,
    pub stringdebug: *const Cvar,
    pub noescapes: *const Cvar,
    pub realtime: *const f64,
    /// _Mem_Alloc: pool, data to resize, size, alignment, file, line
    pub alloc: unsafe extern "C" fn(*mut c_void, *mut c_void, usize, usize, *const c_char, c_int) -> *mut c_void,
    /// _Mem_Free: data, file, line
    pub free: unsafe extern "C" fn(*mut c_void, *const c_char, c_int),
    pub snprintf: unsafe extern "C" fn(*mut c_char, usize, *const c_char, ...) -> c_int,
    pub warning: unsafe extern "C" fn(*mut Prog, *const c_char, ...),
    pub write: unsafe extern "C" fn(*mut c_void, *const c_void, usize) -> i64,
    pub increase_edicts: unsafe extern "C" fn(*mut Prog),
    pub allocation_origin: unsafe extern "C" fn(*mut Prog) -> *const c_char,
    pub is_edict_relevant: unsafe extern "C" fn(*mut Prog, *mut Edict) -> bool,
}

extern "C" {
    static xrs_progs_env: Env;
    pub fn strlen(s: *const c_char) -> usize;
    pub fn strcmp(a: *const c_char, b: *const c_char) -> c_int;
    pub fn atof(s: *const c_char) -> f64;
    pub fn atoi(s: *const c_char) -> c_int;
}

#[inline(always)]
pub unsafe fn env() -> &'static Env {
    &*core::ptr::addr_of!(xrs_progs_env)
}

/// memory of the program's pool, zeroed
pub unsafe fn alloc(prog: *mut Prog, size: usize) -> *mut u8 {
    (env().alloc)((*prog).progs_mempool as *mut c_void, core::ptr::null_mut(), size, 16, c"progs.rs".as_ptr(), line!() as c_int) as *mut u8
}

/// Mem_Free
#[inline(always)]
pub unsafe fn free<T>(data: *const T) {
    (env().free)(data as *mut c_void, c"progs.rs".as_ptr(), line!() as c_int)
}

/// prvm_type_size, and 1 for types the engine doesn't know (the C reads past its table)
#[inline(always)]
pub fn type_size(ty: u32) -> usize {
    match ty {
        EV_VECTOR => 3,
        EV_POINTER => core::mem::size_of::<*const c_void>() / 4,
        _ => 1,
    }
}

/// ISWHITESPACE, which includes the terminator
#[inline(always)]
pub fn is_white(c: u8) -> bool {
    matches!(c, 0 | b' ' | b'\t' | b'\r' | b'\n')
}

/// the text without its terminator
///
/// # Safety
/// `s` is a terminated string that outlives the use.
#[inline(always)]
pub unsafe fn text<'a>(s: *const c_char) -> &'a [u8] {
    core::slice::from_raw_parts(s as *const u8, strlen(s))
}

/// dp_strlcpy: copies up to size - 1 characters, terminates, warns when that cut the text; returns the length
///
/// # Safety
/// `dst` holds `size` bytes, size > 0, `src` is terminated.
pub unsafe fn strlcpy(func: &CStr, line: u32, dst: *mut c_char, src: *const c_char, size: usize) -> usize {
    let n = strlen(src);
    let copied = n.min(size - 1);
    core::ptr::copy(src, dst, copied);
    *dst.add(copied) = 0;
    if n >= size {
        sys::Con_Printf(c"^3%s:%u: src string unterminated or truncated to %lu bytes: \"%s\"\n".as_ptr(), func.as_ptr(), line, (size - 1) as core::ffi::c_ulong, dst);
    }
    copied
}

/// the string defs of a table, one bit each: see find.rs
#[inline(always)]
pub(crate) unsafe fn next_bit(bits: *const u32, from: usize, end: usize) -> usize {
    if from >= end {
        return end;
    }
    let mut w = from / 32;
    let mut word = *bits.add(w) & (!0u32 << (from % 32));
    loop {
        if word != 0 {
            return (w * 32 + word.trailing_zeros() as usize).min(end);
        }
        w += 1;
        if w * 32 >= end {
            return end;
        }
        word = *bits.add(w);
    }
}
