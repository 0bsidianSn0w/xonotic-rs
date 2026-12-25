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

//! The entities of a program: their memory, and which one a new entity gets.
//!
//! The numbers handed out are the C's, which looks at all entities from the first one: the first that is free and may
//! be reused, or a new one behind them. Most of a map's entities stay in use, so here the search starts at the first
//! that may be free at all.

use super::engine::*;
use super::trace::xrs_prvm_shortstacktrace;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// words behind the last entity's fields: the engine reads vectors at offsets a program may define as floats
const FIELDS_SLACK: usize = 2;
/// the least size of an entity's private data (prvm_edict_private_t)
const PRIVATE_SIZE: c_int = size_of::<crate::sys::prvm_edict_private_s>() as c_int;

/// prvm_reuseedicts_always_allow (its bits): at this time any free entity may be reused
static ALWAYS_ALLOW: AtomicU64 = AtomicU64::new(0);

pub fn always_allow(time: f64) {
    ALWAYS_ALLOW.store(time.to_bits(), Relaxed);
}

/// No entity from the first that may be freed up to this one is free. It is behind the entities, in their block; 0 to
/// begin with.
#[inline(always)]
unsafe fn first_free(prog: *mut Prog) -> *mut c_int {
    (*prog).edicts.add((*prog).limit_edicts as usize) as *mut c_int
}

/// Has to follow everything that sets `free` of an entity.
#[inline]
pub unsafe fn note_free(prog: *mut Prog, ed: *const Edict) {
    let first = first_free(prog);
    *first = (*first).min(num_for(prog, ed));
}

unsafe fn resize(prog: *mut Prog, data: *mut c_void, size: usize) -> *mut c_void {
    (progs_env().alloc)((*prog).progs_mempool as *mut c_void, data, size, 16, c"prvm.rs".as_ptr(), line!() as c_int)
}

/// (re)allocates the fields and private data of max_edicts entities, points the entities to them
unsafe fn resize_edicts(prog: *mut Prog, fields: *mut c_void, private: *mut c_void) {
    let (words, size) = ((*prog).entityfields as usize, (*prog).edictprivate_size as usize);
    let n = (*prog).max_edicts as usize;
    (*prog).entityfieldsarea = (*prog).entityfields.wrapping_mul((*prog).max_edicts);
    (*prog).edictsfields.fp = resize(prog, fields, (words * n + FIELDS_SLACK) * 4) as *mut f32;
    (*prog).edictprivate = resize(prog, private, n * size);
    for i in 0..n {
        let ed = &mut *(*prog).edicts.add(i);
        ed.priv_.required = (*prog).edictprivate.byte_add(i * size) as *mut _;
        ed.fields.fp = (*prog).edictsfields.fp.add(i * words);
    }
}

/// PRVM_MEM_Alloc
///
/// # Safety
/// `prog` has its file and its limits; no entities yet.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_allocedicts(prog: *mut Prog) {
    let bound = |min: c_int, n: c_int, max: c_int| if n >= min { n.min(max) } else { min };
    let min = 1 + (*prog).reserved_edicts;
    (*prog).max_edicts = bound(min, (*prog).max_edicts, (*prog).limit_edicts);
    (*prog).num_edicts = bound(min, (*prog).num_edicts, (*prog).max_edicts);
    (*prog).edictprivate_size = (*prog).edictprivate_size.max(PRIVATE_SIZE);
    // all entities there may ever be, so that they stay where they are; and first_free
    (*prog).edicts = resize(prog, null_mut(), (*prog).limit_edicts as usize * size_of::<Edict>() + 8) as *mut Edict;
    resize_edicts(prog, null_mut(), null_mut());
}

/// PRVM_MEM_IncreaseEdicts: room for 256 more entities. Moves the fields of all.
///
/// # Safety
/// `prog` is a loaded program with its entities.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_increaseedicts(prog: *mut Prog) {
    if (*prog).max_edicts >= (*prog).limit_edicts {
        return;
    }
    callback!(prog, begin_increase_edicts);
    (*prog).max_edicts = ((*prog).max_edicts + 256).min((*prog).limit_edicts);
    resize_edicts(prog, (*prog).edictsfields.fp as *mut c_void, (*prog).edictprivate);
    callback!(prog, end_increase_edicts);
}

/// PRVM_AllocationOrigin: where in the QuakeC something is allocated, for the leak test; NULL without it, or if no
/// QuakeC is running (the entities of a map or savegame)
///
/// # Safety
/// `prog` is a loaded program.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_allocationorigin(prog: *mut Prog) -> *const c_char {
    // the smallest multiple of 64 that has room for all of Xonotic's
    const SIZE: usize = 448;
    if !(*prog).leaktest_active || (*prog).depth <= 0 {
        return null_mut();
    }
    let buf = resize(prog, null_mut(), SIZE) as *mut c_char;
    xrs_prvm_shortstacktrace(prog, buf, SIZE);
    buf
}

/// PRVM_ED_ClearEdict: an empty entity, in use, with this moment's origin
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_clearedict(prog: *mut Prog, ed: *mut Edict) {
    core::ptr::write_bytes((*ed).fields.fp, 0, (*prog).entityfields as usize);
    (*ed).free = false;
    (*ed).freetime = realtime();
    forget_origin(ed);
    (*(*ed).priv_.required).allocation_origin = xrs_prvm_allocationorigin(prog);
    callback!(prog, init_edict, ed);
}

unsafe fn forget_origin(ed: *mut Edict) {
    let private = (*ed).priv_.required;
    if !(*private).allocation_origin.is_null() {
        crate::progs::types::free((*private).allocation_origin);
        (*private).allocation_origin = null_mut();
    }
}

/// PRVM_ED_CanAlloc: may a new entity take the place of this one?
///
/// A client that sees an entity turn into another one in the same place would interpolate between them, so a place
/// stays empty for a second after its entity is gone.
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_canalloc(prog: *const Prog, ed: *const Edict) -> bool {
    (*ed).free && may_reuse(prog, (*ed).freetime)
}

unsafe fn may_reuse(prog: *const Prog, freetime: f64) -> bool {
    let now = realtime();
    if f64::from_bits(ALWAYS_ALLOW.load(Relaxed)) == now {
        return true;
    }
    // reuse in the same frame causes trouble in the protocol
    if now <= freetime + 0.1 && (*env().reuse_neverinsameframe).integer != 0 {
        return false;
    }
    // nobody has seen the entities yet, or a second has passed
    freetime < (*prog).starttime + (*env().reuse_startuptime).value as f64 || now > freetime + 1.0
}

/// PRVM_ED_Alloc: an entity that is free and may be reused, or a new one
///
/// # Safety
/// `prog` is a loaded program with its entities.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_alloc(prog: *mut Prog) -> *mut Edict {
    let first = (*prog).reserved_edicts + 1;
    // num_edicts may have become less than what is known to be in use
    let end = (*prog).num_edicts.max(first);
    let mut i = (*first_free(prog)).clamp(first, end);
    while i < end && !(*(*prog).edicts.add(i as usize)).free {
        i += 1;
    }
    *first_free(prog) = i;
    while i < end {
        let ed = (*prog).edicts.add(i as usize);
        if xrs_prvm_canalloc(prog, ed) {
            xrs_prvm_clearedict(prog, ed);
            return ed;
        }
        i += 1;
    }
    if i == (*prog).limit_edicts {
        error!(prog, c"%s: PRVM_ED_Alloc: no free edicts", (*prog).name);
    }
    (*prog).num_edicts += 1;
    if (*prog).num_edicts >= (*prog).max_edicts {
        xrs_prvm_increaseedicts(prog);
    }
    let ed = edict_num(prog, i);
    xrs_prvm_clearedict(prog, ed);
    ed
}

/// PRVM_ED_Free. What refers to the entity still does (chains go on), and its fields stay until it is reused.
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_free(prog: *mut Prog, ed: *mut Edict) {
    // the world and the clients stay
    if num_for(prog, ed) <= (*prog).reserved_edicts {
        return;
    }
    callback!(prog, free_edict, ed);
    (*ed).free = true;
    (*ed).freetime = realtime();
    note_free(prog, ed);
    forget_origin(ed);
}

/// The C behind xrs_progs_parseedict calls this: an entity without any key is free.
///
/// # Safety
/// `ed` is an entity of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_parsed(prog: *mut Prog, ed: *const Edict) {
    if (*ed).free {
        note_free(prog, ed);
    }
}
