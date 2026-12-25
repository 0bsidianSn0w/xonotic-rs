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

//! Builtins that take text apart into parameters or put it together: strcat, strlen, and the cvar functions, whose names
//! may come in several strings.

use super::vm::*;
use crate::progs::types;
use crate::sys::cvar_s;
use core::ffi::{c_char, c_int, c_ulong};
use core::mem::MaybeUninit;

/// the strings of a call; no function has more parameters
const MAX_PARMS: usize = 8;

/// VM_VarString: the strings from parameter `first` on in one, cut with a warning if `out` is full. Returns the length.
/// Without any string `out` is as before.
///
/// # Safety
/// `prog` runs a builtin, `out` holds `size` > 0 bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_varstring(prog: *mut Prog, first: c_int, out: *mut c_char, size: usize) -> usize {
    let vm = Vm(prog);
    let room = size - 1;
    let mut len = 0;
    let mut i = first;
    while i < vm.argc() && len < room {
        let s = vm.string((PARM0 as c_int + i * 3) as usize);
        let n = strlen(s);
        if n <= room - len {
            core::ptr::copy_nonoverlapping(s, out.add(len), n + 1);
            len += n;
        } else {
            let left = room - len;
            core::ptr::copy_nonoverlapping(s, out.add(len), left);
            // (the C has copied one more here, which the terminator replaces after the warning)
            *out.add(room) = 0;
            let text = c"%lu of %lu bytes available, will truncate %lu byte string \"%s\"\n";
            (env().warning)(prog, text.as_ptr(), left as c_ulong, room as c_ulong, n as c_ulong, s);
            len = room;
        }
        i += 1;
    }
    len
}

/// #115 string(string s, ...) strcat
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_strcat(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_strcat", 1, 8);
    let num = match join(vm) {
        Some(num) => num,
        None => {
            let mut text = MaybeUninit::<[c_char; TEXT]>::uninit();
            let text = text.as_mut_ptr().cast::<c_char>();
            let len = xrs_vm_varstring(prog, 0, text, TEXT);
            vm.tempstring(text, len)
        }
    };
    vm.return_int(num);
}

/// All parameters right into the buffer of temporary strings. None, and nothing has happened, if there may be something
/// to print on the way or there's not enough room.
#[inline(always)]
unsafe fn join(vm: Vm) -> Option<c_int> {
    let engine = types::env();
    if (*engine.stringdebug).integer != 0 || (*engine.developer_insane).integer != 0 {
        return None;
    }
    let n = vm.argc() as usize;
    let mut parts = [(core::ptr::null::<c_char>(), 0); MAX_PARMS];
    let mut len = 0;
    for (i, part) in parts[..n].iter_mut().enumerate() {
        // (what is behind a full text isn't looked at: that would tell the collector that it is in use)
        if len >= TEXT - 1 {
            return None;
        }
        let s = vm.string(PARM0 + i * 3);
        *part = (s, strlen(s));
        len += part.1;
    }
    let temp = &raw mut (*vm.0).tempstringsbuf;
    let at = (*temp).cursize;
    if len >= TEXT || at as usize + len + 1 > (*temp).maxsize as usize {
        return None;
    }
    let mut out = (*temp).data.add(at as usize).cast::<c_char>();
    for &(s, n) in &parts[..n] {
        core::ptr::copy_nonoverlapping(s, out, n);
        out = out.add(n);
    }
    *out = 0;
    (*temp).cursize = at + len as c_int + 1;
    Some((*vm.0).stringssize + at)
}

/// #114 float(string s) strlen: in characters
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_strlen(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_strlen", 1);
    vm.return_float(crate::utf8::u8_strlen(vm.string(PARM0)) as f32);
}

/// CF_PRIVATE
const PRIVATE: u32 = 1 << 11;

/// the cvar that the parameters name, null if there is none
#[inline(always)]
unsafe fn cvar(vm: Vm) -> *mut cvar_s {
    let mut text = MaybeUninit::<[c_char; TEXT]>::uninit();
    let mut name = vm.string(PARM0);
    // one string is the usual case, and needs no copy
    if vm.argc() > 1 || strlen(name) >= TEXT {
        name = text.as_ptr().cast();
        xrs_vm_varstring(vm.0, 0, text.as_mut_ptr().cast(), TEXT);
    }
    // VM_CheckEmptyString
    if is_white(*name as u8) {
        vm.error()(c"%s: Bad string".as_ptr(), (*vm.0).name);
    }
    let cmd = (*vm.0).console_cmd;
    (env().find_cvar)((*cmd).cvars, name, (*cmd).cvars_flagsmask)
}

/// the cvar's text as a temporary string; an empty one without a cvar
#[inline(always)]
unsafe fn return_text(vm: Vm, var: *const cvar_s, f: impl FnOnce(*const cvar_s) -> *const c_char) {
    let s = if var.is_null() { c"".as_ptr() } else { f(var) };
    vm.return_int(vm.tempstring(s, strlen(s)));
}

/// #45 float(string s, ...) cvar
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_cvar(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_cvar", 1, 8);
    let var = cvar(vm);
    // (`value` is what atof says of the string: whatever sets one sets the other)
    vm.return_float(if var.is_null() || (*var).flags & PRIVATE != 0 { 0.0 } else { (*var).value });
}

/// #448 string(string s, ...) cvar_string
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_cvar_string(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_cvar_string", 1, 8);
    let var = cvar(vm);
    let private = !var.is_null() && (*var).flags & PRIVATE != 0;
    return_text(vm, if private { core::ptr::null() } else { var }, |v| (*v).string);
}

/// #482 string(string s, ...) cvar_defstring
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_cvar_defstring(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_cvar_defstring", 1, 8);
    return_text(vm, cvar(vm), |v| (*v).defstring);
}

/// #518 string(string s, ...) cvar_description
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_cvar_description(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_cvar_description", 1, 8);
    return_text(vm, cvar(vm), |v| (*v).description);
}
