// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/svvm_cmds.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Edicts in a sphere or box, and the fields of a player that the game sends to its client.

use super::vm::*;
use crate::sys::prvm_edict_t;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null_mut;

/// Room for all edicts, for the two functions below; nothing they call comes back here.
struct Touched(core::cell::UnsafeCell<[*mut prvm_edict_t; MAX_EDICTS]>);
// SAFETY: programs run on one thread
unsafe impl Sync for Touched {}
static TOUCHED: Touched = Touched(core::cell::UnsafeCell::new([null_mut(); MAX_EDICTS]));

/// SV_EntitiesInBox; the profiler counts them
unsafe fn in_box<'a>(vm: Vm, mins: *const f32, maxs: *const f32) -> &'a [*mut prvm_edict_t] {
    let list = TOUCHED.0.get().cast::<*mut prvm_edict_t>();
    // (never more than it is told to)
    let n = (server().entities_in_box)(mins, maxs, MAX_EDICTS as c_int, list).clamp(0, MAX_EDICTS as c_int);
    (*(*vm.0).xfunction).builtinsprofile += n as f64;
    core::slice::from_raw_parts(list, n as usize)
}

/// the field that links the edicts found: `.chain`, or the last parameter
#[inline(always)]
unsafe fn chain_field(vm: Vm, error: &'static CStr) -> isize {
    let field = if vm.argc() == 3 { vm.int(PARM2) } else { (*vm.0).fieldoffsets.chain };
    // (the C lets a program write past the fields)
    if field < 0 || field >= (*vm.0).entityfields {
        vm.error()(error.as_ptr(), (*vm.0).name);
    }
    field as isize
}

/// #22 entity(vector org, float rad[, .entity tofield]) findradius
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_svvm_findradius(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_SV_findradius", 2, 3);
    let field = chain_field(vm, c"VM_SV_findradius: %s doesnt have the specified chain field !");
    let org = vm.vector(PARM0);
    let radius = vm.float(PARM1);
    let mins = org.map(|x| x - (radius + 1.0));
    let maxs = org.map(|x| x + (radius + 1.0));
    let touched = in_box(vm, mins.as_ptr(), maxs.as_ptr());
    let solid_only = !on(server().blowupfallenzombies);
    vm.return_int(chain_near(vm, touched, field, org, radius * radius, solid_only, on(server().findradiusdistancetobox)));
}

/// #566 entity(vector mins, vector maxs[, .entity tofield]) findbox
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_svvm_findbox(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_SV_findbox", 2, 3);
    let field = chain_field(vm, c"VM_SV_findbox: %s doesnt have the specified chain field !");
    let mut chain = 0;
    for &ed in in_box(vm, (*prog).globals.fp.add(PARM0), (*prog).globals.fp.add(PARM1)) {
        *(*ed).fields.ip.offset(field) = chain;
        chain = vm.num_for(ed);
    }
    vm.return_int(chain);
}

/// MIN_VM_STAT, MAX_CL_STATS
const FIRST_STAT: usize = 32;
const STATS: usize = 256;

/// a string of up to 15 characters as four integers. (chars have a sign where the C's have one.)
unsafe fn pack(s: *const c_char) -> [c_int; 4] {
    let mut text = [0 as c_char; 16];
    for i in 0..16 {
        let c = *s.add(i);
        if c == 0 {
            break;
        }
        if i == 15 {
            (env().truncated)(c"VM_SV_UpdateCustomStats".as_ptr(), 16, text.as_ptr());
            break;
        }
        text[i] = c;
    }
    core::array::from_fn(|i| {
        let [a, b, c, d] = [0, 1, 2, 3].map(|j| text[i * 4 + j] as c_int);
        (a + b * 256 + c * 65536).wrapping_add(d * 16777216)
    })
}

/// VM_SV_UpdateCustomStats: the fields of `ent` that the program has named with SV_AddStat, into a client's stats
///
/// # Safety
/// The server's program `prog` is loaded, `ent` is an edict, `stats` holds MAX_CL_STATS numbers.
#[no_mangle]
pub unsafe extern "C" fn xrs_svvm_updatecustomstats(prog: *mut Prog, ent: *mut prvm_edict_t, stats: *mut c_int) {
    let vm = Vm(prog);
    let last = *server().customstats_last;
    let list = core::slice::from_raw_parts(server().customstats, STATS);
    let fields = (*ent).fields.ip;
    let count = (*vm.0).entityfields as u32;
    for (i, stat) in list.iter().enumerate().take((last + 1).max(0) as usize).skip(FIRST_STAT) {
        if stat.kind == 0 {
            continue;
        }
        // (the C reads past the fields)
        let value = if (stat.field as u32) < count { *fields.add(stat.field as usize) } else { 0 };
        match stat.kind {
            // (SV_AddStat leaves room for the four)
            1 if i + 4 <= STATS => stats.add(i).cast::<[c_int; 4]>().write(pack(crate::progs::strings::get_string(prog, value))),
            2 => *stats.add(i) = float_to_int(f32::from_bits(value as u32)),
            8 => *stats.add(i) = value,
            _ => {}
        }
    }
}
