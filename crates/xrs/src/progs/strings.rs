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

//! String numbers (string_t): what QuakeC holds instead of pointers.
//!
//! - 0 .. stringssize: constant strings of the program file
//! - then the tempstrings buffer, emptied when QuakeC returns to the engine
//! - KNOWNBASE + i: knownstrings[i], zone strings (strzone) and strings the engine owns
//!
//! QuakeC can see and store the numbers, so every one handed out is the C's: the lowest slot that holds an address,
//! and for a new string the first free slot from firstfreeknownstring on. The C finds both by walking the array;
//! here an index sits behind it, in the same allocation:
//! - a bit per slot in use, so the search for a free one tests 64 slots at a time;
//! - a hash of the addresses. An address can be in several slots (the engine freed a string that is still known and
//!   the memory came back as a new one), so a lookup takes the lowest slot of its chain.
//!
//! Everything that writes knownstrings is in this file. When the array is full it grows by half instead of 128
//! slots, and the old one is freed (the C leaves it to the pool).

use super::types::*;
use crate::sys;
use core::ffi::{c_char, c_int};
use core::ptr::null;

/// VM_TEMPSTRING_MAXSIZE
const TEMPSTRING_MAX: usize = LINE;
/// slots are added in steps of this, a multiple of 64 (the sweep reads flags in blocks of 64)
const GROW: usize = 128;

/// the index behind knownstrings
pub(crate) struct Index {
    /// one bit per slot that isn't NULL
    pub used: *mut u64,
    /// per slot: the next slot of the chain + 1
    next: *mut u32,
    /// per hash: the first slot + 1
    head: *mut u32,
    shift: u32,
}

impl Index {
    fn bytes(max: usize) -> usize {
        max * 8 + max / 64 * 8 + (max + max.next_power_of_two()) * 4
    }

    /// `max` is maxknownstrings, a multiple of 64 and not 0
    #[inline(always)]
    pub unsafe fn of(strings: *mut *const c_char, max: usize) -> Index {
        let used = strings.add(max) as *mut u64;
        let next = used.add(max / 64) as *mut u32;
        Index { used, next, head: next.add(max), shift: 64 - max.next_power_of_two().trailing_zeros() }
    }

    #[inline(always)]
    unsafe fn chain(&self, s: *const c_char) -> *mut u32 {
        self.head.add(((s as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> self.shift) as usize)
    }

    /// slot `i` now holds `s`
    #[inline(always)]
    unsafe fn add(&self, i: usize, s: *const c_char) {
        if s.is_null() {
            return;
        }
        *self.used.add(i / 64) |= 1 << (i % 64);
        let head = self.chain(s);
        *self.next.add(i) = *head;
        *head = i as u32 + 1;
    }

    /// slot `i` no longer holds `s`
    #[inline(always)]
    unsafe fn remove(&self, i: usize, s: *const c_char) {
        if s.is_null() {
            return;
        }
        *self.used.add(i / 64) &= !(1 << (i % 64));
        let mut link = self.chain(s);
        while *link != 0 {
            let at = *link as usize - 1;
            if at == i {
                *link = *self.next.add(i);
                return;
            }
            link = self.next.add(at);
        }
    }

    /// the lowest slot below `num` that holds `s`
    #[inline(always)]
    unsafe fn find(&self, strings: *mut *const c_char, num: usize, s: *const c_char) -> Option<usize> {
        let mut best = num;
        let mut at = *self.chain(s);
        while at != 0 {
            let i = at as usize - 1;
            if *strings.add(i) == s && i < best {
                best = i;
            }
            at = *self.next.add(i);
        }
        (best < num).then_some(best)
    }

    /// the first free slot from `from` on, `num` if there is none below it
    #[inline(always)]
    unsafe fn free_slot(&self, from: usize, num: usize) -> usize {
        if from >= num {
            return from;
        }
        let mut w = from / 64;
        let mut free = !*self.used.add(w) & (!0u64 << (from % 64));
        while free == 0 {
            w += 1;
            if w * 64 >= num {
                return num;
            }
            free = !*self.used.add(w);
        }
        (w * 64 + free.trailing_zeros() as usize).min(num)
    }
}

#[inline(always)]
pub(crate) unsafe fn index(prog: *mut Prog) -> Index {
    Index::of((*prog).knownstrings, (*prog).maxknownstrings as usize)
}

/// everything that isn't a constant string
unsafe fn get_other(prog: *mut Prog, num: i32) -> *const c_char {
    let empty = c"".as_ptr();
    let debug = (*env().stringdebug).integer != 0;
    let warn = env().warning;
    if num < 0 {
        if debug {
            warn(prog, c"PRVM_GetString: Invalid string offset (%i < 0)\n".as_ptr(), num);
        }
        return empty;
    }
    let temp = &(*prog).tempstringsbuf;
    if num as i64 <= (*prog).stringssize as i64 + temp.maxsize as i64 {
        let num = num - (*prog).stringssize;
        if num < temp.cursize {
            return temp.data.add(num as usize) as *const c_char;
        }
        if debug {
            warn(prog, c"PRVM_GetString: Invalid temp-string offset (%i >= %i prog->tempstringsbuf.cursize)\n".as_ptr(), num, temp.cursize);
        }
        return empty;
    }
    if num & KNOWNBASE == 0 {
        if debug {
            warn(prog, c"PRVM_GetString: Invalid constant-string offset (%i >= %i prog->stringssize)\n".as_ptr(), num, (*prog).stringssize);
        }
        return empty;
    }
    let num = num - KNOWNBASE;
    if num >= (*prog).numknownstrings {
        if debug {
            warn(prog, c"PRVM_GetString: Invalid zone-string offset (%i >= %i)\n".as_ptr(), num, (*prog).numknownstrings);
        }
        return empty;
    }
    let s = *(*prog).knownstrings.add(num as usize);
    if s.is_null() {
        if debug {
            warn(prog, c"PRVM_GetString: Invalid zone-string offset (%i has been freed)\n".as_ptr(), num);
        }
        return empty;
    }
    mark(prog, num as usize);
    s
}

/// The string is in use: the collector spares it. The flags are nearly always set already, then the line stays
/// clean.
#[inline(always)]
pub(crate) unsafe fn mark(prog: *mut Prog, num: usize) {
    let f = (*prog).knownstrings_flags.add(num);
    if *f & (FLAG_GCMARK | FLAG_GCPRUNE) != FLAG_GCMARK {
        *f = (*f & !FLAG_GCPRUNE) | FLAG_GCMARK;
    }
}

#[inline(always)]
pub(crate) unsafe fn get_string(prog: *mut Prog, num: i32) -> *const c_char {
    // negative numbers are large ones here
    if (num as u32) < (*prog).stringssize as u32 {
        return (*prog).strings.add(num as usize);
    }
    get_other(prog, num)
}

/// PRVM_GetString
///
/// # Safety
/// `prog` is a program of xrs_progs_load, or one with only known and temp strings.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_getstring(prog: *mut Prog, num: c_int) -> *const c_char {
    get_string(prog, num)
}

#[cold]
unsafe fn grow(prog: *mut Prog, needed: usize) {
    let p = &mut *(&raw mut (*prog).knownstrings);
    let old = (*prog).maxknownstrings as usize;
    let num = (*prog).numknownstrings as usize;
    let max = (old + (old / 2).max(GROW)).max(needed + 1).next_multiple_of(GROW);
    let (old_strings, old_flags, old_origin) = (*p, (*prog).knownstrings_flags, (*prog).knownstrings_origin);
    let strings = alloc(prog, Index::bytes(max)) as *mut *const c_char;
    let flags = alloc(prog, max);
    let leaktest = (*prog).leaktest_active;
    let origin = if leaktest { alloc(prog, max * 8) as *mut *const c_char } else { old_origin };
    let new = Index::of(strings, max);
    if num > 0 {
        core::ptr::copy_nonoverlapping(old_strings, strings, num);
        core::ptr::copy_nonoverlapping(old_flags, flags, num);
        if leaktest {
            core::ptr::copy_nonoverlapping(old_origin, origin, num);
        }
        for i in 0..num {
            new.add(i, *strings.add(i));
        }
    }
    if !old_strings.is_null() {
        (env().free)(old_strings as _);
        (env().free)(old_flags as _);
        if leaktest && !old_origin.is_null() {
            (env().free)(old_origin as _);
        }
    }
    *p = strings;
    (*prog).knownstrings_flags = flags;
    (*prog).knownstrings_origin = origin;
    (*prog).maxknownstrings = max as c_int;
}

#[inline(always)]
unsafe fn free_slot(prog: *mut Prog) -> usize {
    let (first, num) = ((*prog).firstfreeknownstring.max(0) as usize, (*prog).numknownstrings as usize);
    if first >= num {
        first
    } else {
        index(prog).free_slot(first, num)
    }
}

/// PRVM_NewKnownString: `i` is what free_slot returned
#[inline(always)]
unsafe fn new_known_string(prog: *mut Prog, i: usize, flags: u8, s: *const c_char) {
    if i as c_int >= (*prog).numknownstrings {
        if i as c_int >= (*prog).maxknownstrings {
            grow(prog, i);
        }
        (*prog).numknownstrings += 1;
    }
    (*prog).firstfreeknownstring = i as c_int + 1;
    *(*prog).knownstrings.add(i) = s;
    index(prog).add(i, s);
    // in use right now, spare it until the next pass
    *(*prog).knownstrings_flags.add(i) = flags;
    if (*prog).leaktest_active {
        *(*prog).knownstrings_origin.add(i) = null();
    }
}

/// frees the memory and the slot of a zone string
pub(crate) unsafe fn free_slot_of(prog: *mut Prog, i: usize) {
    let s = *(*prog).knownstrings.add(i);
    index(prog).remove(i, s);
    (env().free)(s as _);
    *(*prog).knownstrings.add(i) = null();
    *(*prog).knownstrings_flags.add(i) = 0;
    (*prog).firstfreeknownstring = (*prog).firstfreeknownstring.min(i as c_int);
}

/// PRVM_SetEngineString; -1: the string is one of the program's constants (an error)
#[inline(always)]
pub(crate) unsafe fn set_engine_string(prog: *mut Prog, s: *const c_char) -> c_int {
    if s.is_null() {
        return 0;
    }
    let (at, strings) = (s as usize, (*prog).strings as usize);
    if at >= strings && at - strings <= (*prog).stringssize as usize {
        return -1;
    }
    let temp = &(*prog).tempstringsbuf;
    if at >= temp.data as usize && at - (temp.data as usize) < temp.maxsize as usize {
        return (*prog).stringssize + (at - temp.data as usize) as c_int;
    }
    if (*prog).numknownstrings > 0 {
        if let Some(i) = index(prog).find((*prog).knownstrings, (*prog).numknownstrings as usize, s) {
            return KNOWNBASE + i as c_int;
        }
    }
    if (*env().developer_insane).integer != 0 {
        sys::Con_DPrintf(c"new engine string %p = \"%s\"\n".as_ptr(), s, s);
    }
    let i = free_slot(prog);
    new_known_string(prog, i, FLAG_GCMARK | FLAG_ENGINE, s);
    KNOWNBASE + i as c_int
}

/// # Safety
/// As `xrs_progs_getstring`; `s` is NULL or a string that stays where it is.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_setenginestring(prog: *mut Prog, s: *const c_char) -> c_int {
    set_engine_string(prog, s)
}

/// PRVM_ChangeEngineString: 0 and the old address, 1: no such string, 2: not an engine string
///
/// # Safety
/// As `xrs_progs_setenginestring`.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_changeenginestring(prog: *mut Prog, num: c_int, s: *const c_char, old: *mut *const c_char) -> c_int {
    let i = num.wrapping_sub(KNOWNBASE);
    if i < 0 || i >= (*prog).numknownstrings {
        return 1;
    }
    let i = i as usize;
    if *(*prog).knownstrings_flags.add(i) & FLAG_ENGINE == 0 {
        return 2;
    }
    let slot = (*prog).knownstrings.add(i);
    *old = *slot;
    if *old != s {
        let index = index(prog);
        index.remove(i, *slot);
        *slot = s;
        index.add(i, s);
    }
    0
}

/// Makes room for `size` more bytes; false: the buffer would be over 256 MB. The text to be added may be in the old
/// buffer, which is therefore returned to be freed after the copy.
#[cold]
unsafe fn grow_temp(prog: *mut Prog, size: usize, old_data: &mut *mut u8) -> bool {
    let temp = &mut *(&raw mut (*prog).tempstringsbuf);
    let needed = temp.cursize as usize + size;
    if needed >= 1 << 28 {
        return false;
    }
    let old = temp.maxsize;
    temp.maxsize = temp.maxsize.max(65536);
    while (temp.maxsize as usize) < needed {
        temp.maxsize *= 2;
    }
    if temp.maxsize != old || temp.data.is_null() {
        sys::Con_DPrintf(c"PRVM_SetTempString %s: enlarging tempstrings buffer (%iKB -> %iKB)\n".as_ptr(), (*prog).name, old / 1024, temp.maxsize / 1024);
        *old_data = temp.data;
        temp.data = alloc(prog, temp.maxsize as usize);
        if !old_data.is_null() {
            core::ptr::copy_nonoverlapping(*old_data, temp.data, temp.cursize as usize);
        }
    }
    true
}

/// PRVM_SetTempString; -1: out of tempstring memory (an error)
///
/// # Safety
/// `s` is NULL or has `slen` characters and one more byte.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_settempstring(prog: *mut Prog, s: *const c_char, slen: usize) -> c_int {
    if s.is_null() || slen >= TEMPSTRING_MAX {
        return 0;
    }
    let size = slen + 1;
    if (*env().developer_insane).integer != 0 {
        sys::Con_DPrintf(c"PRVM_SetTempString %s: cursize %i, new tempstring size %lu\n".as_ptr(), (*prog).name, (*prog).tempstringsbuf.cursize, size as core::ffi::c_ulong);
    }
    let temp = &raw mut (*prog).tempstringsbuf;
    let at = (*temp).cursize;
    let mut old = core::ptr::null_mut();
    if ((*temp).maxsize as usize) < at as usize + size && !grow_temp(prog, size, &mut old) {
        return -1;
    }
    core::ptr::copy_nonoverlapping(s as *const u8, (*temp).data.add(at as usize), size);
    (*temp).cursize = at + size as c_int;
    if !old.is_null() {
        (env().free)(old as _);
    }
    // the C asks PRVM_SetEngineString, which answers this for an address in the buffer
    (*prog).stringssize + at
}

#[inline(always)]
pub(crate) unsafe fn alloc_string(prog: *mut Prog, size: usize, pointer: *mut *mut c_char) -> c_int {
    if size == 0 {
        if !pointer.is_null() {
            *pointer = core::ptr::null_mut();
        }
        return 0;
    }
    let i = free_slot(prog);
    let s = alloc(prog, size) as *mut c_char;
    new_known_string(prog, i, FLAG_GCMARK, s);
    if (*prog).leaktest_active {
        *(*prog).knownstrings_origin.add(i) = (env().allocation_origin)(prog);
    }
    if !pointer.is_null() {
        *pointer = s;
    }
    KNOWNBASE + i as c_int
}

/// PRVM_AllocString
///
/// # Safety
/// As `xrs_progs_getstring`; `pointer` is NULL or writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_allocstring(prog: *mut Prog, size: usize, pointer: *mut *mut c_char) -> c_int {
    alloc_string(prog, size, pointer)
}

/// PRVM_FreeString: 0, or 1: the NULL string, 2: a constant, 3: already freed, 4: no flags, 5: no such string
///
/// # Safety
/// As `xrs_progs_getstring`.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_freestring(prog: *mut Prog, num: c_int) -> c_int {
    if num == 0 {
        return 1;
    }
    if num >= 0 && num < (*prog).stringssize {
        return 2;
    }
    if num < KNOWNBASE || num - KNOWNBASE >= (*prog).numknownstrings {
        return 5;
    }
    let i = (num - KNOWNBASE) as usize;
    if (*(*prog).knownstrings.add(i)).is_null() {
        return 3;
    }
    if *(*prog).knownstrings_flags.add(i) == 0 {
        return 4;
    }
    free_slot_of(prog, i);
    if (*prog).leaktest_active {
        let origin = *(*prog).knownstrings_origin.add(i);
        if !origin.is_null() {
            // the C leaves the dangling pointer too; the slot's next string overwrites it
            (env().free)(origin as _);
        }
    }
    0
}
