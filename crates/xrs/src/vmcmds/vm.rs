// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Access to a program for the common builtins, and the table of what they use from the engine.

pub(crate) use crate::qcvm::*;
use crate::fsys::types::QFile;
use crate::matrix::Matrix4x4;
use crate::progs::{strings, types};
use crate::sys::{cvar_s, cvar_state_s, frameblend_t, framegroupblend_t, model_t, prvm_edict_t};
use core::ffi::{c_char, c_int, c_uint, c_void, CStr};

pub(crate) use crate::progs::types::is_white;
pub(crate) use crate::vmstr::libc::strlen;

/// VM_TEMPSTRING_MAXSIZE and MAX_INPUTLINE
pub const TEXT: usize = types::LINE;
/// the entries of the token arrays
pub const MAX_TOKENS: usize = TEXT / 2;

/// xrs_vmcmds_env_t of engine/xrs_vmcmds.h
#[repr(C)]
pub struct Env {
    /// SVVM_prog, CLVM_prog
    pub server: *mut Prog,
    pub client: *mut Prog,
    /// what tokenize found, for argv and the like
    pub num_tokens: *mut c_int,
    pub tokens: *mut c_int,
    pub tokens_start: *mut c_int,
    pub tokens_end: *mut c_int,
    pub tokenize_string: *mut c_char,
    pub com_token: *mut c_char,
    pub com_token_len: *mut c_uint,
    pub developer_extra: *const cvar_s,

    pub warning: unsafe extern "C" fn(*mut Prog, *const c_char, ...),
    pub dprintf: unsafe extern "C" fn(*const c_char, ...),
    /// what dp_strlcpy prints when it cuts a text: function, size, the text that is left
    pub truncated: unsafe extern "C" fn(*const c_char, usize, *const c_char),
    /// PRVM_EDICT_NUM_ERROR: does not return
    pub edict_error: unsafe extern "C" fn(*mut Prog, c_uint, *const c_char, c_int) -> c_uint,
    /// _Mem_Alloc: pool, data to resize, size, alignment, file, line
    pub alloc: unsafe extern "C" fn(*mut c_void, *mut c_void, usize, usize, *const c_char, c_int) -> *mut c_void,
    /// _Mem_Free: data, file, line
    pub free: unsafe extern "C" fn(*mut c_void, *const c_char, c_int),
    pub find_cvar: unsafe extern "C" fn(*mut cvar_state_s, *const c_char, c_uint) -> *mut cvar_s,
    /// opens a file for reading, in data/ or else as it is named
    pub open_data: unsafe extern "C" fn(*const c_char) -> *mut QFile,
    pub close: unsafe extern "C" fn(*mut QFile) -> c_int,
    /// CL_GetModelFromEdict
    pub client_model: unsafe extern "C" fn(*mut prvm_edict_t) -> *mut model_t,
    /// CL_GetEntityMatrix
    pub client_matrix: unsafe extern "C" fn(*mut Prog, *mut prvm_edict_t, *mut Matrix4x4, bool),
    /// VM_FrameBlendFromFrameGroupBlend, VM_UpdateEdictSkeleton
    pub frameblend: unsafe extern "C" fn(*mut frameblend_t, *const framegroupblend_t, *const model_t, f64),
    pub update_skeleton: unsafe extern "C" fn(*mut Prog, *mut prvm_edict_t, *const model_t, *const frameblend_t),
}

extern "C" {
    static xrs_vmcmds_env: Env;
}

#[inline(always)]
pub fn env() -> &'static Env {
    // SAFETY: the engine's constant table
    unsafe { &*core::ptr::addr_of!(xrs_vmcmds_env) }
}

/// what of a program needs the table, or its strings
pub trait Host {
    /// PRVM_G_STRING
    unsafe fn string(self, ofs: usize) -> *const c_char;
    /// PRVM_SetTempString; an error of the program if there is no memory left
    unsafe fn tempstring(self, s: *const c_char, len: usize) -> c_int;
    unsafe fn edict_num(self, num: c_int, file: &'static str, line: u32) -> *mut prvm_edict_t;
}

impl Host for Vm {
    #[inline(always)]
    unsafe fn string(self, ofs: usize) -> *const c_char {
        strings::get_string(self.0, self.int(ofs))
    }
    #[inline(always)]
    unsafe fn tempstring(self, s: *const c_char, len: usize) -> c_int {
        // the usual case, without a call
        let temp = &raw mut (*self.0).tempstringsbuf;
        let at = (*temp).cursize;
        if !s.is_null() && len < TEXT && at as usize + len < (*temp).maxsize as usize && (*types::env().developer_insane).integer == 0 {
            (*temp).cursize = at + len as c_int + 1;
            core::ptr::copy_nonoverlapping(s.cast::<u8>(), (*temp).data.add(at as usize), len + 1);
            return (*self.0).stringssize + at;
        }
        let num = strings::xrs_progs_settempstring(self.0, s, len);
        if num < 0 {
            out_of_tempstrings(self, len);
        }
        num
    }
    #[inline(always)]
    unsafe fn edict_num(self, num: c_int, file: &'static str, line: u32) -> *mut prvm_edict_t {
        let mut num = num as u32;
        if num >= (*self.0).max_edicts as u32 {
            num = bad_edict(self.0, num, file, line);
        }
        (*self.0).edicts.add(num as usize)
    }
}

#[cold]
#[inline(never)]
unsafe fn bad_edict(prog: *mut Prog, num: u32, file: &'static str, line: u32) -> u32 {
    (env().edict_error)(prog, num, file.as_ptr() as *const c_char, line as c_int)
}

/// as in PRVM_SetTempString
#[cold]
#[inline(never)]
unsafe fn out_of_tempstrings(vm: Vm, len: usize) -> ! {
    let text = c"PRVM_SetTempString %s: ran out of tempstring memory!  (refusing to grow tempstring buffer over 256MB, cursize %i, new tempstring size %lu)\n";
    vm.error()(text.as_ptr(), (*vm.0).name, (*vm.0).tempstringsbuf.cursize, (len + 1) as core::ffi::c_ulong)
}

/// Mem_Alloc in the program's pool: zeroed
#[inline(always)]
pub unsafe fn alloc(vm: Vm, size: usize) -> *mut u8 {
    (env().alloc)((*vm.0).progs_mempool.cast(), core::ptr::null_mut(), size, 16, c"vmcmds.rs".as_ptr(), line!() as c_int).cast()
}

/// Mem_Free
#[inline(always)]
pub unsafe fn free<T>(data: *mut T) {
    (env().free)(data.cast(), c"vmcmds.rs".as_ptr(), line!() as c_int)
}

/// dp_strlcpy(dst, src, sizeof(dst)) to a buffer of TEXT bytes; `func` is the C function that did it
#[inline(always)]
pub unsafe fn copy_text(func: &CStr, dst: *mut c_char, src: *const c_char) -> usize {
    let len = strlen(src);
    let n = len.min(TEXT - 1);
    core::ptr::copy(src, dst, n);
    *dst.add(n) = 0;
    if len > n {
        (env().truncated)(func.as_ptr(), TEXT, dst);
    }
    n
}
