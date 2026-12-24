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

//! String buffers: bufstr_get, bufstr_set, bufstr_add, bufstr_free, buf_loadfile and buf_cvarlist. Making, deleting and
//! sorting them is C, which does nothing or little itself there.

use super::files::{next_line, Line};
use super::vm::*;
use crate::fsys::pattern::xrs_matchpattern_with_separator;
use crate::progs::types::text;
use core::ffi::{c_char, c_int, c_uchar};
use core::ptr::{copy_nonoverlapping, null_mut};

/// prvm_stringbuffer_t
#[repr(C)]
pub struct StringBuffer {
    pub max_strings: c_int,
    /// slots in use, with empty ones between them; the last is never empty
    pub num_strings: c_int,
    /// each allocated with just the size it needs
    pub strings: *mut *mut c_char,
    pub origin: *const c_char,
    pub flags: c_uchar,
}

/// the buffer that a parameter names (Mem_ExpandableArray_RecordAtIndex), or null
#[inline(always)]
unsafe fn buffer(vm: Vm, parm: usize) -> *mut StringBuffer {
    let array = &(*vm.0).stringbuffersarray;
    let index = vm.float_int(parm) as isize as usize;
    // (always 64, but for a program that isn't there)
    let per = array.numrecordsperarray;
    let (i, j) = if per == 64 {
        (index / 64, index % 64)
    } else if per > 0 {
        (index / per, index % per)
    } else {
        return null_mut();
    };
    if i >= array.numarrays {
        return null_mut();
    }
    let records = &*array.arrays.add(i);
    if *records.allocflags.add(j) == 0 {
        return null_mut();
    }
    records.data.add(j * array.recordsize).cast()
}

/// BufStr_Expand: room for a string at `index`
#[inline(always)]
unsafe fn expand(vm: Vm, b: &mut StringBuffer, index: c_int) {
    if b.max_strings > index {
        return;
    }
    let old = b.strings;
    b.max_strings = b.max_strings.wrapping_mul(2).max(128);
    while b.max_strings <= index {
        b.max_strings *= 2;
    }
    b.strings = alloc(vm, b.max_strings as usize * size_of::<*mut c_char>()).cast();
    if b.num_strings > 0 {
        copy_nonoverlapping(old, b.strings, b.num_strings as usize);
    }
    if !old.is_null() {
        free(old);
    }
}

/// BufStr_Shrink: no empty slots at the end, and no array for a buffer without strings
#[inline(always)]
unsafe fn shrink(b: &mut StringBuffer) {
    while b.num_strings > 0 && (*b.strings.add(b.num_strings as usize - 1)).is_null() {
        b.num_strings -= 1;
    }
    if b.num_strings == 0 {
        b.max_strings = 0;
        if !b.strings.is_null() {
            free(b.strings);
        }
        b.strings = null_mut();
    }
}

/// puts a copy of a string into an empty slot, which there is
#[inline(always)]
unsafe fn put(vm: Vm, b: &mut StringBuffer, index: c_int, s: *const c_char, len: usize) {
    b.num_strings = b.num_strings.max(index + 1);
    let copy = alloc(vm, len + 1).cast::<c_char>();
    // the memory is zeroed: that's the terminator
    copy_nonoverlapping(s, copy, len);
    *b.strings.add(index as usize) = copy;
}

/// #465 string(float bufhandle, float string_index) bufstr_get
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_bufstr_get(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_bufstr_get", 2);
    vm.return_int(0);
    let b = buffer(vm, PARM0);
    if b.is_null() {
        warning!(vm, c"VM_bufstr_get: invalid buffer %i\n", vm.float_int(PARM0));
        return;
    }
    let index = vm.float_int(PARM1);
    if index < 0 || index >= (*b).num_strings {
        return;
    }
    let s = *(*b).strings.add(index as usize);
    if !s.is_null() {
        vm.return_int(vm.tempstring(s, strlen(s)));
    }
}

/// #466 void(float bufhandle, float string_index, string str) bufstr_set
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_bufstr_set(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_bufstr_set", 3);
    let b = buffer(vm, PARM0);
    if b.is_null() {
        warning!(vm, c"VM_bufstr_set: invalid buffer %i\n", vm.float_int(PARM0));
        return;
    }
    let index = vm.float_int(PARM1);
    if !(0..1000000).contains(&index) {
        warning!(vm, c"VM_bufstr_set: invalid string index %i\n", index);
        return;
    }
    // BufStr_Set; the string is never NULL, so there is nothing to shrink
    let s = vm.string(PARM2);
    let b = &mut *b;
    let len = strlen(s);
    if index < b.num_strings {
        let old = *b.strings.add(index as usize);
        if !old.is_null() {
            // counters and the like: the same block will do
            if strlen(old) == len {
                core::ptr::copy(s, old, len);
                return;
            }
            free(old);
        }
    } else {
        expand(vm, b, index);
    }
    put(vm, b, index, s, len);
}

/// #467 float(float bufhandle, string str, float order) bufstr_add: in the first free slot, or with `order` at the end
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_bufstr_add(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_bufstr_add", 3);
    let b = buffer(vm, PARM0);
    let handle = vm.float_int(PARM0);
    vm.return_float(-1.0);
    if b.is_null() {
        warning!(vm, c"VM_bufstr_add: invalid buffer %i\n", handle);
        return;
    }
    if vm.int(PARM1) == 0 {
        warning!(vm, c"VM_bufstr_add: can not add an empty string to buffer %i\n", handle);
        return;
    }
    let s = vm.string(PARM1);
    let b = &mut *b;
    let mut index = 0;
    if vm.float_int(PARM2) != 0 {
        index = b.num_strings;
    } else {
        while index < b.num_strings && !(*b.strings.add(index as usize)).is_null() {
            index += 1;
        }
    }
    expand(vm, b, index);
    put(vm, b, index, s, strlen(s));
    vm.return_float(index as f32);
}

/// #468 void(float bufhandle, float string_index) bufstr_free
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_bufstr_free(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_bufstr_free", 2);
    let b = buffer(vm, PARM0);
    if b.is_null() {
        warning!(vm, c"VM_bufstr_free: invalid buffer %i\n", vm.float_int(PARM0));
        return;
    }
    let index = vm.float_int(PARM1);
    if index < 0 {
        warning!(vm, c"VM_bufstr_free: invalid string index %i\n", index);
        return;
    }
    let b = &mut *b;
    if index < b.num_strings {
        let slot = b.strings.add(index as usize);
        if !(*slot).is_null() {
            free(*slot);
            *slot = null_mut();
        }
    }
    shrink(b);
}

/// #535 float(string filename, float bufhandle) buf_loadfile: adds the lines of a file
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_buf_loadfile(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_buf_loadfile", 2);
    let name = vm.string(PARM0);
    let file = (env().open_data)(name);
    if file.is_null() {
        if on(env().developer_extra) {
            warning!(vm, c"VM_buf_loadfile: failed to open file %s\n", name);
        }
        vm.return_float(0.0);
        return;
    }
    let b = buffer(vm, PARM1);
    if b.is_null() {
        warning!(vm, c"VM_buf_loadfile: invalid buffer %i\n", vm.float_int(PARM1));
        (env().close)(file);
        vm.return_float(0.0);
        return;
    }
    let b = &mut *b;
    let mut line = Line::new();
    while let Some(s) = next_line(file, &mut line) {
        // (a line is cut at its first NUL)
        let len = s.iter().position(|&c| c == 0).unwrap_or(s.len());
        let index = b.num_strings;
        expand(vm, b, index);
        put(vm, b, index, s.as_ptr().cast(), len);
    }
    (env().close)(file);
    vm.return_float(1.0);
}

/// buf_cvarlist's test for a name: the pattern matches, or the name starts with it
struct Pattern<'a> {
    pattern: &'a [u8],
    wild: bool,
}

impl Pattern<'_> {
    #[inline(always)]
    unsafe fn matches(&self, name: *const c_char) -> bool {
        if self.wild {
            // (`pattern` is terminated)
            return xrs_matchpattern_with_separator(name, self.pattern.as_ptr().cast(), false, c"".as_ptr(), false);
        }
        // stops at the first difference, so not behind the name's end
        self.pattern.iter().enumerate().all(|(i, &c)| *name.add(i) as u8 == c)
    }
}

/// #517 void(float bufhandle, string pattern[, string antipattern]) buf_cvarlist: the names of all cvars that match the
/// first and not the second
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_buf_cvarlist(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_buf_cvarlist", 2, 3);
    let b = buffer(vm, PARM0);
    if b.is_null() {
        // (the C's text, too)
        warning!(vm, c"VM_bufstr_free: invalid buffer %i\n", vm.float_int(PARM0));
        return;
    }
    let b = &mut *b;
    let pattern = |s| {
        let pattern = text(s);
        Pattern { pattern, wild: pattern.iter().any(|c| matches!(c, b'*' | b'?')) }
    };
    let partial = pattern(vm.string(PARM1));
    let anti = pattern(if vm.argc() == 3 { vm.string(PARM2) } else { c"".as_ptr() });

    for i in 0..b.num_strings as usize {
        let s = *b.strings.add(i);
        if !s.is_null() {
            free(s);
        }
    }
    if !b.strings.is_null() {
        free(b.strings);
        b.strings = null_mut();
    }
    let mut names = Vec::new();
    let mut var = (*(*(*prog).console_cmd).cvars).vars;
    while !var.is_null() {
        let name = (*var).name;
        if (partial.pattern.is_empty() || partial.matches(name)) && (anti.pattern.is_empty() || !anti.matches(name)) {
            names.push(name);
        }
        var = (*var).next;
    }
    b.max_strings = names.len() as c_int;
    b.num_strings = 0;
    if !names.is_empty() {
        b.strings = alloc(vm, names.len() * size_of::<*mut c_char>()).cast();
    }
    for (i, &name) in names.iter().enumerate() {
        put(vm, b, i as c_int, name, strlen(name));
    }
}
