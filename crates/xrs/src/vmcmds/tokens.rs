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

//! tokenize and tokenize_console: a text into words. argv and the like, in C, read the arrays that these fill.

use super::vm::*;
use crate::msg::token::{xrs_com_parsetoken_console, xrs_com_parsetoken_quakec};
use core::ffi::{c_char, CStr};

#[inline(always)]
unsafe fn tokenize(vm: Vm, func: &CStr, mut parse: impl FnMut(*mut *const c_char) -> bool) {
    let env = env();
    let text = env.tokenize_string;
    copy_text(func, text, vm.string(PARM0));
    let mut p = text as *const c_char;
    let mut n = 0;
    *env.num_tokens = 0;
    while n < MAX_TOKENS {
        // where the token starts is behind the space
        while *p != 0 && is_white(*p as u8) {
            p = p.add(1);
        }
        *env.tokens_start.add(n) = p.offset_from(text) as i32;
        if !parse(&mut p) {
            break;
        }
        *env.tokens_end.add(n) = p.offset_from(text) as i32;
        *env.tokens.add(n) = vm.tempstring(env.com_token, *env.com_token_len as usize);
        n += 1;
        // (after each one: running out of memory ends the program here)
        *env.num_tokens = n as i32;
    }
    vm.return_float(n as f32);
}

/// #441 float(string s) tokenize
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_tokenize(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_tokenize", 1);
    let env = env();
    tokenize(vm, c"VM_tokenize", |p| xrs_com_parsetoken_quakec(p, false, env.com_token, env.com_token_len));
}

/// #514 float(string s) tokenize_console: as the console splits its commands
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_tokenize_console(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_tokenize_console", 1);
    let env = env();
    tokenize(vm, c"VM_tokenize_console", |p| xrs_com_parsetoken_console(p, env.com_token, env.com_token_len));
}
