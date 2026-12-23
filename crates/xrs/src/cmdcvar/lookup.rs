// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cvar.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Console commands and cvars (replaces the text handling and the lookups of engine/cmd.c and engine/cvar.c).

//! The cvar hash table. QuakeC asks for cvars by name many times per frame, so this is where the time goes.
//!
//! The table has a slot for every CRC a name can have. The C walked from slot to hash entry to cvar to name, each
//! somewhere else in memory, after going over the name twice (strlen, then a CRC a byte at a time). Here the length
//! and the CRC come from one pass, and the hash entry holds the name it was linked under, so a lookup touches the
//! slot, one cache line of the entry, and the cvar that the caller wants anyway.
//!
//! The C compared a name with the cvar's own name and all its aliases, for each entry of the chain. That finds the
//! same cvar: each name and alias has an entry of its own in the chain of its hash, the newest first, and an alias
//! can only be newer than the cvar's own name.

use super::engine::{libc::strcmp, xrs_cvar_alloc_node};
use super::types::{CvarState, HashNode};
use crate::msg::crc::TABLES;
use crate::sys::cvar_s;
use core::ffi::{c_char, c_uint};
use core::ptr::{addr_of_mut, null_mut};

/// The CRC (crc_block) and the length of a name. Four characters at a time: only the lookups of the first two of them
/// have to wait for the CRC of what came before.
///
/// # Safety
/// `name` is NUL-terminated.
#[inline(always)]
unsafe fn hash(name: *const u8) -> (u16, usize) {
    #[inline(always)]
    fn one(crc: u16, a: u8) -> u16 {
        (crc << 8) ^ TABLES[0][((crc >> 8) as u8 ^ a) as usize]
    }
    #[inline(always)]
    fn two(crc: u16, a: u8, b: u8) -> u16 {
        TABLES[1][((crc >> 8) as u8 ^ a) as usize] ^ TABLES[0][(crc as u8 ^ b) as usize]
    }
    let mut crc = 0xffffu16;
    let mut n = 0;
    loop {
        // one by one, so that nothing behind the terminator is read
        let a = *name.add(n);
        if a == 0 {
            return (crc, n);
        }
        let b = *name.add(n + 1);
        if b == 0 {
            return (one(crc, a), n + 1);
        }
        let c = *name.add(n + 2);
        if c == 0 {
            return (two(crc, a, b), n + 2);
        }
        let d = *name.add(n + 3);
        if d == 0 {
            return (one(two(crc, a, b), c), n + 3);
        }
        crc = TABLES[3][((crc >> 8) as u8 ^ a) as usize] ^ TABLES[2][(crc as u8 ^ b) as usize] ^ TABLES[1][c as usize] ^ TABLES[0][d as usize];
        n += 4;
    }
}

/// `len` equal bytes? Names are short: not worth a call to memcmp.
///
/// # Safety
/// `a` and `b` have `len` bytes.
#[inline(always)]
unsafe fn equal(a: *const u8, b: *const u8, len: usize) -> bool {
    let word = |p: *const u8, i: usize| (p.add(i) as *const u64).read_unaligned();
    if len >= 8 {
        let mut i = 0;
        while i + 8 < len {
            if word(a, i) != word(b, i) {
                return false;
            }
            i += 8;
        }
        // the last 8, which may overlap the ones before
        return word(a, len - 8) == word(b, len - 8);
    }
    (0..len).all(|i| *a.add(i) == *b.add(i))
}

/// The link to the hash entry of `name`: a table slot, or the `next` of the entry before. Null if there is none with
/// any of the flags.
///
/// # Safety
/// `cvars` is the engine's cvar_state_t, `name` NUL-terminated.
#[inline(always)]
pub(super) unsafe fn find_link(cvars: *mut CvarState, name: *const c_char, neededflags: c_uint) -> *mut *mut HashNode {
    let name = name as *const u8;
    let (crc, len) = hash(name);
    let mut link = (addr_of_mut!((*cvars).hashtable) as *mut *mut HashNode).add(crc as usize);
    loop {
        let node = *link;
        if node.is_null() {
            return null_mut();
        }
        if (*node).name_len as usize == len && equal(name, addr_of_mut!((*node).name) as *const u8, len) && (*(*node).cvar).flags & neededflags != 0 {
            return link;
        }
        link = addr_of_mut!((*node).next);
    }
}

/// Cvar_FindVar
///
/// # Safety
/// As `find_link`.
#[inline(always)]
pub(super) unsafe fn find(cvars: *mut CvarState, name: *const c_char, neededflags: c_uint) -> *mut cvar_s {
    let link = find_link(cvars, name, neededflags);
    if link.is_null() {
        null_mut()
    } else {
        (**link).cvar
    }
}

/// adds the hash entry of a name or an alias, in front of others with the same hash
///
/// # Safety
/// As `find_link`; `var` stays valid while it is linked.
pub(super) unsafe fn link_name(cvars: *mut CvarState, name: *const c_char, var: *mut cvar_s) {
    let name = name as *const u8;
    let (crc, len) = hash(name);
    let node = xrs_cvar_alloc_node(core::mem::offset_of!(HashNode, name) + len + 1) as *mut HashNode;
    (*node).cvar = var;
    (*node).name_len = len as c_uint;
    core::ptr::copy_nonoverlapping(name, addr_of_mut!((*node).name) as *mut u8, len + 1);
    let slot = (addr_of_mut!((*cvars).hashtable) as *mut *mut HashNode).add(crc as usize);
    (*node).next = *slot;
    *slot = node;
}

/// The cvar that was linked last, and into which list. Config files and the engine create cvars in groups with the
/// same prefix, so the place of the next one is often a few steps behind it instead of thousands from the start.
static mut LAST: (*mut CvarState, *mut cvar_s) = (null_mut(), null_mut());

/// to be called before `var` leaves the list
///
/// # Safety
/// On the thread that changes cvars.
pub(super) unsafe fn forget(var: *mut cvar_s) {
    if LAST.1 == var {
        LAST = (null_mut(), null_mut());
    }
}

/// Cvar_Link: puts a new cvar into the sorted list and the hash table
///
/// # Safety
/// As `link_name`; no cvar of this name is in the list.
pub(super) unsafe fn link(cvars: *mut CvarState, var: *mut cvar_s) {
    let name = (*var).name;
    let (last_cvars, last) = LAST;
    let mut current = null_mut::<cvar_s>();
    if last_cvars == cvars && !(*cvars).vars.is_null() && strcmp((*last).name, name) < 0 {
        current = last;
    }
    let mut next = if current.is_null() { (*cvars).vars } else { (*current).next };
    while !next.is_null() && strcmp((*next).name, name) < 0 {
        current = next;
        next = (*next).next;
    }
    if current.is_null() {
        (*cvars).vars = var;
    } else {
        (*current).next = var;
    }
    (*var).next = next;
    LAST = (cvars, var);
    link_name(cvars, name, var);
}

/// Cvar_FindVar
///
/// # Safety
/// `cvars` is the engine's cvar_state_t, `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_find(cvars: *mut CvarState, name: *const c_char, neededflags: c_uint) -> *mut cvar_s {
    find(cvars, name, neededflags)
}

/// Cvar_VariableValueOr. The C parsed the cvar's string again each time; `value` is the result of just that, kept up
/// to date by everything that sets the string.
///
/// # Safety
/// As `xrs_cvar_find`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_value_or(cvars: *mut CvarState, name: *const c_char, def: f32, neededflags: c_uint) -> f32 {
    let var = find(cvars, name, neededflags);
    if var.is_null() {
        def
    } else {
        (*var).value
    }
}

/// Cvar_FindVarAfter: the next cvar with any of the flags behind the named one, or from the start for an empty name
///
/// # Safety
/// As `xrs_cvar_find`.
#[no_mangle]
pub unsafe extern "C" fn xrs_cvar_find_after(cvars: *mut CvarState, prev_name: *const c_char, neededflags: c_uint) -> *mut cvar_s {
    let mut var = if *prev_name == 0 {
        (*cvars).vars
    } else {
        let prev = find(cvars, prev_name, neededflags);
        if prev.is_null() {
            return prev;
        }
        (*prev).next
    };
    while !var.is_null() && (*var).flags & neededflags == 0 {
        var = (*var).next;
    }
    var
}
