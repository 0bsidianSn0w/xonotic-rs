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

//! Searches through all edicts: find, findfloat, findflags, the three that chain what they find, and nextent.
//!
//! The fields of an edict are 3 to 4 KB from those of the next one, where the CPU's own prefetching doesn't follow, so
//! the loops ask for them some edicts ahead.

use super::vm::*;
use crate::progs::types::strcmp;
use core::ffi::{c_char, c_int};

/// how many edicts ahead the fields are fetched
const AHEAD: usize = 6;

/// The edict numbers from `first` on that aren't free, with their value of a field, until `f` returns true; that
/// edict's number, or 0. Counts the edicts looked at for the profiler.
#[inline(always)]
unsafe fn search(vm: Vm, first: c_int, field: c_int, mut f: impl FnMut(c_int, *mut c_int) -> bool) -> c_int {
    let prog = vm.0;
    // (the C reads whatever is there)
    if field < 0 || field >= (*prog).entityfields {
        return 0;
    }
    let (field, stride) = (field as usize, (*prog).entityfields as usize * AHEAD);
    let (num, edicts) = ((*prog).num_edicts, (*prog).edicts);
    let mut found = 0;
    let mut e = first;
    while e < num {
        let ed = edicts.add(e as usize);
        e += 1;
        let value = (*ed).fields.ip.add(field);
        prefetch(value.wrapping_add(stride));
        if !(*ed).free && f(e - 1, value) {
            found = e - 1;
            break;
        }
    }
    (*(*prog).xfunction).builtinsprofile += (e - first).max(0) as f64;
    found
}

/// is a string field equal to `s`?
struct Matcher {
    s: *const c_char,
    /// The last constant string compared, and the result: edicts of a kind are often next to each other and share
    /// their strings.
    last: (c_int, bool),
}

impl Matcher {
    #[inline(always)]
    fn new(s: *const c_char) -> Self {
        Matcher { s, last: (-1, false) }
    }
    #[inline(always)]
    unsafe fn matches(&mut self, vm: Vm, num: c_int) -> bool {
        if num == self.last.0 {
            return self.last.1;
        }
        let t = crate::progs::strings::get_string(vm.0, num);
        let same = *t == *self.s && (*t == 0 || strcmp(t, self.s) == 0);
        // (others may give a warning each time)
        if (num as u32) < (*vm.0).stringssize as u32 {
            self.last = (num, same);
        }
        same
    }
}

/// #18 entity(entity start, .string field, string match) find
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_find(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_find", 3);
    let start = vm.num_for(edict!(vm, vm.int(PARM0)));
    let mut s = Matcher::new(vm.string(PARM2));
    vm.return_int(search(vm, start + 1, vm.int(PARM1), |_, v| s.matches(vm, *v)));
}

/// #98 entity(entity start, .float field, float match) findfloat, and with entity fields findentity
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_findfloat(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_findfloat", 3);
    let start = vm.num_for(edict!(vm, vm.int(PARM0)));
    let s = vm.float(PARM2);
    vm.return_int(search(vm, start + 1, vm.int(PARM1), |_, v| *v.cast::<f32>() == s));
}

/// #449 entity(entity start, .float field, float match) findflags
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_findflags(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_findflags", 3);
    let start = vm.num_for(edict!(vm, vm.int(PARM0)));
    let s = vm.float_int(PARM2);
    vm.return_int(search(vm, start + 1, vm.int(PARM1), |_, v| has_flags(v, s)));
}

/// (zero has no flags, -0 neither)
#[inline(always)]
unsafe fn has_flags(v: *const c_int, flags: c_int) -> bool {
    float_to_int(*v.cast::<f32>()) & flags != 0
}

/// the field that links the edicts found: `.chain`, or the last parameter
macro_rules! chain_field {
    ($vm:expr, $name:literal) => {{
        parms!($vm, $name, 2, 3);
        let field = if $vm.argc() == 3 { $vm.int(PARM2) } else { (*$vm.0).fieldoffsets.chain };
        // (the C lets a program write past the fields)
        if field < 0 || field >= (*$vm.0).entityfields {
            $vm.error()(concat!($name, ": %s doesnt have the specified chain field !\0").as_ptr() as *const c_char, (*$vm.0).name);
        }
        field as usize
    }};
}

/// all edicts that match, each linked to the one before it; returns the last
#[inline(always)]
unsafe fn chain(vm: Vm, chainfield: usize, mut f: impl FnMut(*mut c_int) -> bool) {
    let field = vm.int(PARM0);
    let mut chain = 0;
    search(vm, 1, field, |e, v| {
        if f(v) {
            // (same edict: its fields start where the value is, less the field)
            *v.sub(field as usize).add(chainfield) = chain;
            chain = e;
        }
        false
    });
    vm.return_int(chain);
}

/// #402 entity(.string field, string match[, .entity tofield]) findchain
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_findchain(prog: *mut Prog) {
    let vm = Vm(prog);
    let to = chain_field!(vm, "VM_findchain");
    let mut s = Matcher::new(vm.string(PARM1));
    chain(vm, to, |v| s.matches(vm, *v));
}

/// #403 entity(.float field, float match[, .entity tofield]) findchainfloat, and with entity fields findchainentity
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_findchainfloat(prog: *mut Prog) {
    let vm = Vm(prog);
    let to = chain_field!(vm, "VM_findchainfloat");
    let s = vm.float(PARM1);
    chain(vm, to, |v| *v.cast::<f32>() == s);
}

/// #450 entity(.float field, float match[, .entity tofield]) findchainflags
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_findchainflags(prog: *mut Prog) {
    let vm = Vm(prog);
    let to = chain_field!(vm, "VM_findchainflags");
    let s = vm.float_int(PARM1);
    chain(vm, to, |v| has_flags(v, s));
}

/// #47 entity(entity ent) nextent
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_nextent(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_nextent", 1);
    let mut e = vm.num_for(edict!(vm, vm.int(PARM0)));
    loop {
        (*(*prog).xfunction).builtinsprofile += 1.0;
        e += 1;
        if e == (*prog).num_edicts {
            vm.return_int(0);
            return;
        }
        // from an edict behind the last one this goes on to the error of a bad number
        if !(*edict!(vm, e)).free {
            vm.return_int(e);
            return;
        }
    }
}
