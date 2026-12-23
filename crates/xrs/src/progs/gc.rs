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

//! Garbage collection of zone strings, and the leak test's searches for references.
//!
//! The collector does a bit of work per frame, limited by a number of defs, fields and strings to look at. What a
//! call looks at and changes is the C's, so references to freed strings are erased in the same frame. (As in the
//! C, every string is marked as used from its creation on and nothing takes that mark away, so the sweep never
//! frees one.) What is faster:
//! - one bit per def tells string defs from others, so other defs aren't read;
//! - an entity's fields are kilobytes long, so going through one field of all entities misses the cache every
//!   time: the next ones are fetched ahead;
//! - one bit per slot tells whether a string was freed, and the sweep tests the flags of 16 slots at a time.

use super::find::string_bits;
use super::strings::{free_slot_of, get_string, index, mark};
use super::types::*;
use crate::sys;
use core::ffi::{c_char, c_int};

const START: c_int = 0;
const GLOBALS_MARK: c_int = 1;
const FIELDS_MARK: c_int = 2;
const KNOWNSTRINGS_SWEEP: c_int = 3;

/// how many entities ahead to fetch
const AHEAD: usize = 12;

#[inline(always)]
fn prefetch(p: *const i32) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a prefetch can't fault
    unsafe {
        core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(p as *const i8)
    };
    #[cfg(not(target_arch = "x86_64"))]
    let _ = p;
}

/// What a reference in a global or field says about its string.
struct Marker {
    prog: *mut Prog,
    used: *const u64,
    num: u32,
}

impl Marker {
    unsafe fn new(prog: *mut Prog) -> Marker {
        let used = if (*prog).numknownstrings > 0 { index(prog).used } else { core::ptr::null_mut() };
        Marker { prog, used, num: (*prog).numknownstrings.max(0) as u32 }
    }

    /// marks the string of a reference; false: it was freed
    #[inline(always)]
    unsafe fn visit(&self, s: i32) -> bool {
        if s & KNOWNBASE == 0 {
            return true;
        }
        let num = s.wrapping_sub(KNOWNBASE) as u32;
        // not a string number at all (the C checks this for globals only)
        if num >= self.num {
            return true;
        }
        if *self.used.add(num as usize / 64) >> (num % 64) & 1 == 0 {
            return false;
        }
        mark(self.prog, num as usize);
        true
    }
}

unsafe fn mark_globals(prog: *mut Prog, limit: i32) {
    let gc = &raw mut (*prog).gc;
    let num = (*prog).numglobaldefs.max(0) as usize;
    let from = (*gc).globals_mark_progress.max(0) as usize;
    let end = num.min(from + limit.max(0) as usize);
    let bits = string_bits((*prog).globaldefs, num);
    if from < end && !bits.is_null() {
        let marker = Marker::new(prog);
        let globals = (*prog).globals.ip;
        let words = (*prog).numglobals.max(0) as usize + GLOBALS_SLACK;
        let mut i = next_bit(bits, from, end);
        while i < end {
            let d = &*(*prog).globaldefs.add(i);
            let ofs = d.ofs as usize;
            if ofs < words && !marker.visit(*globals.add(ofs)) {
                sys::Con_DPrintf(c"PRVM_GarbageCollection: Found bogus strzone reference in global %i (global name: \"%s\"), erasing reference".as_ptr(), d.ofs, get_string(prog, d.s_name));
                *globals.add(ofs) = 0;
            }
            i = next_bit(bits, i + 1, end);
        }
    }
    if from < end {
        (*gc).globals_mark_progress = end as c_int;
    }
    if (*gc).globals_mark_progress >= (*prog).numglobaldefs {
        (*gc).stage += 1;
    }
}

unsafe fn mark_fields(prog: *mut Prog, mut limit: i32) {
    let gc = &raw mut (*prog).gc;
    let num = (*prog).numfielddefs.max(0) as usize;
    let bits = string_bits((*prog).fielddefs, num);
    let marker = Marker::new(prog);
    let stride = (*prog).entityfields.max(0) as usize;
    let fields = (*prog).edictsfields.ip;
    while ((*gc).fields_mark_progress as usize) < num && limit > 0 {
        let at = (*gc).fields_mark_progress as usize;
        let next = if bits.is_null() { num } else { next_bit(bits, at, num) };
        if next != at {
            (*gc).fields_mark_progress_entity = 0;
            (*gc).fields_mark_progress = next as c_int;
            continue;
        }
        let d = &*(*prog).fielddefs.add(at);
        let from = (*gc).fields_mark_progress_entity;
        let end = (*prog).num_edicts.min(from.saturating_add(limit)).max(from);
        let ofs = d.ofs as usize;
        // entities have their fields up to max_edicts
        let there = if ofs < stride { (end as usize).min((*prog).max_edicts.max(0) as usize) } else { 0 };
        for e in from as usize..there {
            let p = fields.add(e * stride + ofs);
            prefetch(p.wrapping_add(AHEAD * stride));
            if !marker.visit(*p) {
                sys::Con_DPrintf(c"PRVM_GarbageCollection: Found bogus strzone reference in edict %i field %i (field name: \"%s\"), erasing reference".as_ptr(), e as c_int, d.ofs, get_string(prog, d.s_name));
                *p = 0;
            }
        }
        limit -= end - from;
        (*gc).fields_mark_progress_entity = end;
        if end >= (*prog).num_edicts {
            (*gc).fields_mark_progress_entity = 0;
            (*gc).fields_mark_progress += 1;
        }
    }
    if (*gc).fields_mark_progress >= (*prog).numfielddefs {
        (*gc).stage += 1;
    }
}

/// one bit per slot of a block of 64: neither marked nor the engine's
#[inline(always)]
unsafe fn unmarked(flags: *const u8) -> u64 {
    let mut m = 0u64;
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::*;
        let mask = _mm_set1_epi8((FLAG_GCMARK | FLAG_ENGINE) as i8);
        for k in 0..4 {
            let v = _mm_and_si128(_mm_loadu_si128(flags.add(k * 16) as *const __m128i), mask);
            m |= (_mm_movemask_epi8(_mm_cmpeq_epi8(v, _mm_setzero_si128())) as u64) << (k * 16);
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    for k in 0..64 {
        m |= ((*flags.add(k) & (FLAG_GCMARK | FLAG_ENGINE) == 0) as u64) << k;
    }
    m
}

unsafe fn sweep(prog: *mut Prog, limit: i32, notify: bool) {
    let gc = &raw mut (*prog).gc;
    let from = (*gc).knownstrings_sweep_progress.max(0) as usize;
    let end = ((*prog).numknownstrings.max(0) as usize).min(from + limit.max(0) as usize);
    if from < end {
        let used = index(prog).used;
        let flags = (*prog).knownstrings_flags;
        let mut w = from / 64;
        while w * 64 < end {
            // maxknownstrings is a power of two, at least 128
            let mut m = unmarked(flags.add(w * 64)) & *used.add(w);
            if w * 64 < from {
                m &= !0u64 << (from % 64);
            }
            if end - w * 64 < 64 {
                m &= !(!0u64 << (end % 64));
            }
            while m != 0 {
                let i = w * 64 + m.trailing_zeros() as usize;
                m &= m - 1;
                if *flags.add(i) & FLAG_GCPRUNE == 0 {
                    // freed if it is still unmarked in the next pass
                    *flags.add(i) |= FLAG_GCPRUNE;
                    continue;
                }
                if notify {
                    sys::Con_DPrintf(c"prvm_garbagecollection_notify: %s: freeing unreferenced string %i: \"%s\"\n".as_ptr(), (*prog).name, i as c_int, *(*prog).knownstrings.add(i));
                }
                free_slot_of(prog, i);
            }
            w += 1;
        }
        (*gc).knownstrings_sweep_progress = end as c_int;
    }
    if (*gc).knownstrings_sweep_progress >= (*prog).numknownstrings {
        (*gc).stage += 1;
    }
}

/// PRVM_GarbageCollection: `limit` defs, fields or strings of the current stage
///
/// # Safety
/// `prog` is a loaded program with its entities.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_gc(prog: *mut Prog, limit: c_int, strings: bool, notify: bool) {
    match (*prog).gc.stage {
        START => (*prog).gc.stage += 1,
        GLOBALS_MARK => mark_globals(prog, limit),
        FIELDS_MARK => mark_fields(prog, limit),
        KNOWNSTRINGS_SWEEP if !strings => (*prog).gc.stage += 1,
        KNOWNSTRINGS_SWEEP => sweep(prog, limit, notify),
        _ => (*prog).gc = core::mem::zeroed(),
    }
}

/// offsets of the defs of one type
unsafe fn offsets(defs: *const Def, n: c_int, ty: u32, limit: usize) -> Vec<usize> {
    (0..n.max(0) as usize).map(|i| &*defs.add(i)).filter(|d| d.type_ & !DEF_SAVEGLOBAL == ty && (d.ofs as usize) < limit).map(|d| d.ofs as usize).collect()
}

/// a set of small numbers
struct Set(Vec<u64>);
impl Set {
    fn new(n: usize) -> Set {
        Set(vec![0; n / 64 + 1])
    }
    fn insert(&mut self, i: i32) {
        if let Some(w) = self.0.get_mut(i as u32 as usize / 64) {
            *w |= 1 << (i as u32 % 64);
        }
    }
    fn has(&self, i: usize) -> bool {
        self.0[i / 64] >> (i % 64) & 1 != 0
    }
}

/// The string part of PRVM_LeakTest: prints the zone strings no global and no entity refers to. The C searches
/// everything once per string (PRVM_IsStringReferenced), this collects the references once.
///
/// # Safety
/// `prog` is a loaded program with its entities and leaktest_active.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_leakedstrings(prog: *mut Prog) -> bool {
    let num = (*prog).numknownstrings.max(0) as usize;
    let mut referenced = Set::new(num);
    for ofs in offsets((*prog).globaldefs, (*prog).numglobaldefs, EV_STRING, (*prog).numglobals as usize + GLOBALS_SLACK) {
        referenced.insert((*(*prog).globals.ip.add(ofs)).wrapping_sub(KNOWNBASE));
    }
    let fields = offsets((*prog).fielddefs, (*prog).numfielddefs, EV_STRING, (*prog).entityfields as usize);
    for j in 0..(*prog).num_edicts.min((*prog).max_edicts).max(0) as usize {
        let ed = &*(*prog).edicts.add(j);
        if !ed.free {
            for &ofs in &fields {
                referenced.insert((*ed.fields.ip.add(ofs)).wrapping_sub(KNOWNBASE));
            }
        }
    }
    let mut leaked = false;
    for i in 0..num {
        let s = *(*prog).knownstrings.add(i);
        if s.is_null() || *(*prog).knownstrings_flags.add(i) == 0 {
            continue;
        }
        let origin = *(*prog).knownstrings_origin.add(i);
        if !origin.is_null() && !referenced.has(i) {
            sys::Con_Printf(c"Unreferenced string found!\n  Value: %s\n  Origin: %s\n".as_ptr(), s, origin);
            leaked = true;
        }
    }
    leaked
}

/// PRVM_IsEdictReferenced's comparison of target names (prvm_leaktest_follow_targetname)
unsafe fn is_target(prog: *mut Prog, edict: usize, stage: i32, targetname: *const c_char, target_ofs: usize) -> bool {
    for j in 0..(*prog).num_edicts as usize {
        let ed = &*(*prog).edicts.add(j);
        if (*ed.priv_.required).mark >= stage && j != edict && strcmp(get_string(prog, *ed.fields.ip.add(target_ofs)), targetname) == 0 {
            return true;
        }
    }
    false
}

/// PRVM_MarkReferencedEdicts: sets the mark of every entity that is relevant or that an entity with a mark refers
/// to. The C goes through all entities once per unmarked entity and stage; here each stage collects the references
/// once. Entities marked during a stage already count for those after them, as in the C.
///
/// Returns 0, or 1 when a global holds an invalid entity number, which is then in `bad` (an error).
///
/// # Safety
/// `prog` is a loaded program with its entities. `targetname` and `target` are the offsets of these fields, or
/// negative to not follow target names.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_markedicts(prog: *mut Prog, targetname: c_int, target: c_int, bad: *mut c_int) -> c_int {
    let num = (*prog).num_edicts.min((*prog).max_edicts).max(0) as usize;
    let edict = |j: usize| (*prog).edicts.add(j);
    let mark = |j: usize| &raw mut (*(*edict(j)).priv_.required).mark;
    for j in 0..num {
        if !(*edict(j)).free {
            *mark(j) = (env().is_edict_relevant)(prog, edict(j)) as c_int;
        }
    }
    for i in 0..(*prog).numglobaldefs.max(0) as usize {
        let d = &*(*prog).globaldefs.add(i);
        if d.type_ & !DEF_SAVEGLOBAL != EV_ENTITY {
            continue;
        }
        let e = *(*prog).globals.ip.add(d.ofs as usize);
        if e >= (*prog).max_edicts {
            sys::Con_Printf(c"Invalid entity reference from global %s.\n".as_ptr(), get_string(prog, d.s_name));
            continue;
        }
        if e < 0 {
            *bad = e;
            return 1;
        }
        *mark(e as usize) = 1;
    }

    let fields = offsets((*prog).fielddefs, (*prog).numfielddefs, EV_ENTITY, (*prog).entityfields as usize);
    let words = (*prog).entityfields;
    let follow = (0..words).contains(&targetname) && (0..words).contains(&target);
    let mut referenced = Set::new(num);
    let add = |set: &mut Set, j: usize| {
        for &ofs in &fields {
            set.insert(*(*edict(j)).fields.ip.add(ofs));
        }
    };
    let mut stage = 1;
    loop {
        let mut found = false;
        referenced.0.fill(0);
        for j in 0..num {
            if *mark(j) >= stage {
                add(&mut referenced, j);
            }
        }
        for j in 0..num {
            if (*edict(j)).free || *mark(j) != 0 {
                continue;
            }
            let mut hit = referenced.has(j);
            if follow && !hit {
                let name = get_string(prog, *(*edict(j)).fields.ip.add(targetname as usize));
                hit = *name != 0 && is_target(prog, j, stage, name, target as usize);
            }
            if hit {
                *mark(j) = stage + 1;
                add(&mut referenced, j);
                found = true;
            }
        }
        stage += 1;
        if !found {
            break;
        }
    }
    sys::Con_DPrintf(c"leak check used %d stages to find all references\n".as_ptr(), stage);
    0
}
