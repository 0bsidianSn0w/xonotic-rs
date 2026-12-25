// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_exec.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Entering and leaving a function of the interpreter. Native code (prvm_native.c) does it itself.

use super::engine::*;
use core::ffi::c_int;

const MAX_STACK_DEPTH: c_int = 1024;

/// Copies the locals of a function, mostly few. The last block may overlap the one before it.
#[inline(always)]
unsafe fn copy_words(from: *const i32, to: *mut i32, n: usize) {
    if n < 4 {
        for i in 0..n {
            *to.add(i) = *from.add(i);
        }
        return;
    }
    let block = |i: usize| to.add(i).cast::<[i32; 4]>().write_unaligned(from.add(i).cast::<[i32; 4]>().read_unaligned());
    let mut i = 0;
    while i + 4 < n {
        block(i);
        i += 4;
    }
    block(n - 4);
}

/// PRVM_EnterFunction: returns the statement before the function's first
///
/// # Safety
/// `f` is NULL or a function of the loaded program `prog` that is not a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_enter(prog: *mut Prog, f: *mut Function) -> c_int {
    if f.is_null() {
        error!(prog, c"PRVM_EnterFunction: NULL function in %s", (*prog).name);
    }
    let fun = &mut *f;
    let entry = (*prog).stack.as_mut_ptr().add((*prog).depth as usize);
    (*entry).s = (*prog).xstatement;
    (*entry).f = (*prog).xfunction;
    // what it has now; leaving adds what it has then
    (*entry).profile_acc = -fun.profile;
    (*entry).tprofile_acc = -fun.tprofile + -fun.tbprofile;
    (*entry).builtinsprofile_acc = -fun.builtinsprofile;
    (*prog).depth += 1;
    if (*prog).depth >= MAX_STACK_DEPTH {
        error!(prog, c"stack overflow");
    }

    // a function may be running already: its locals are saved
    let globals = (*prog).globals.ip;
    let used = (*prog).localstack_used;
    let locals = fun.locals.max(0);
    if locals as usize > (*prog).localstack.len() - used as usize {
        error!(prog, c"PRVM_ExecuteProgram: locals stack overflow in %s", (*prog).name);
    }
    let mut to = globals.offset(fun.parm_start as isize);
    copy_words(to, (*prog).localstack.as_mut_ptr().add(used as usize), locals as usize);
    (*prog).localstack_used = used + locals;

    // word after word: a program may have its locals where the parameters are
    for i in 0..fun.numparms.clamp(0, 8) as usize {
        let from = globals.add(4 + i * 3);
        match fun.parm_size[i] {
            1 => *to = *from,
            3 => {
                *to = *from;
                *to.add(1) = *from.add(1);
                *to.add(2) = *from.add(2);
            }
            n => {
                for j in 0..n as usize {
                    *to.add(j) = *from.add(j);
                }
            }
        }
        to = to.add(fun.parm_size[i] as usize);
    }

    fun.recursion += 1;
    (*prog).xfunction = f;
    fun.first_statement - 1
}

/// PRVM_LeaveFunction: returns the statement of the call
///
/// # Safety
/// `prog` is a loaded program.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_leave(prog: *mut Prog) -> c_int {
    if (*prog).depth <= 0 {
        error!(prog, c"prog stack underflow in %s", (*prog).name);
    }
    if (*prog).xfunction.is_null() {
        error!(prog, c"PR_LeaveFunction: NULL function in %s", (*prog).name);
    }
    let f = &mut *(*prog).xfunction;
    let locals = f.locals.max(0);
    (*prog).localstack_used -= locals;
    if (*prog).localstack_used < 0 {
        error!(prog, c"PRVM_ExecuteProgram: locals stack underflow in %s", (*prog).name);
    }
    copy_words((*prog).localstack.as_ptr().add((*prog).localstack_used as usize), (*prog).globals.ip.offset(f.parm_start as isize), locals as usize);

    (*prog).depth -= 1;
    f.recursion -= 1;
    let entry = (*prog).stack.as_mut_ptr().add((*prog).depth as usize);
    (*prog).xfunction = (*entry).f;
    // what the call cost, with all it called
    (*entry).profile_acc += f.profile;
    (*entry).tprofile_acc += f.tprofile + f.tbprofile;
    (*entry).builtinsprofile_acc += f.builtinsprofile;
    if (*prog).depth > 0 {
        let caller = entry.sub(1);
        (*caller).profile_acc += (*entry).profile_acc;
        (*caller).tprofile_acc += (*entry).tprofile_acc;
        (*caller).builtinsprofile_acc += (*entry).builtinsprofile_acc;
    }
    // counted once if the function called itself
    if f.recursion == 0 {
        f.profile_total += (*entry).profile_acc;
        f.tprofile_total += (*entry).tprofile_acc;
        f.builtinsprofile_total += (*entry).builtinsprofile_acc;
    }
    (*entry).s
}
