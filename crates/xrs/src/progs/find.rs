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

//! Finding defs and functions by name.
//!
//! The C compares the name with every def until one matches, for about 600 names at every load and for every key of
//! every map entity. Here each table has a hash index behind it. It returns the def the C returns, the first one
//! with that name:
//! - names in the program's constant strings never change (nothing writes prog->strings after loading), so those
//!   defs are hashed. The chains are ascending, so the first match is the lowest.
//! - other names (engine strings of the required defs, or nonsense from a bad file) go through PRVM_GetString as in
//!   the C. They are on a list of their own and are compared one by one, up to the hashed match.
//!
//! The index also has one bit per def that is of type ev_string, for the garbage collector.

use super::strings::get_string;
use super::types::*;
use core::ffi::{c_char, c_uint};
use core::ptr::null_mut;

/// Behind the last element of a table: this, `mask + 1` heads, `n` links, `n` bits (all u32).
/// Heads and links are index + 1, so zeroed memory is an empty index.
#[repr(C)]
struct Header {
    /// number of heads - 1, 0 = no index
    mask: u32,
    /// first def with a name that isn't constant
    dynamic: u32,
}

pub trait Named {
    fn s_name(&self) -> i32;
    fn is_string(&self) -> bool {
        false
    }
}
impl Named for Def {
    #[inline(always)]
    fn s_name(&self) -> i32 {
        self.s_name
    }
    fn is_string(&self) -> bool {
        self.type_ == EV_STRING
    }
}
impl Named for Function {
    #[inline(always)]
    fn s_name(&self) -> i32 {
        self.s_name
    }
}

fn heads(n: usize) -> usize {
    n.next_power_of_two().max(2)
}

/// bytes of a table of `n` elements with its index
pub fn table_bytes<T>(n: usize) -> usize {
    n * size_of::<T>() + size_of::<Header>() + (heads(n) + n + n / 32 + 1) * 4
}

#[inline(always)]
fn hash(name: &[u8]) -> u32 {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut h = name.len() as u64;
    let mut chunks = name.chunks_exact(8);
    for c in &mut chunks {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(K);
    }
    let mut last = 0u64;
    for &c in chunks.remainder() {
        last = last << 8 | c as u64;
    }
    h = (h.rotate_left(5) ^ last).wrapping_mul(K);
    (h >> 32) as u32
}

/// Fills the index of a table (allocated with `table_bytes`, zeroed behind the elements).
///
/// # Safety
/// All `n` elements are set; prog->strings is terminated at stringssize.
pub unsafe fn build<T: Named>(prog: *mut Prog, table: *mut T, n: usize) {
    let h = table.add(n) as *mut Header;
    let mask = heads(n) as u32 - 1;
    let head = h.add(1) as *mut u32;
    let next = head.add(mask as usize + 1);
    let bits = next.add(n);
    // from the last to the first, so chains ascend
    for i in (0..n).rev() {
        let d = &*table.add(i);
        let s = d.s_name();
        let first = if (s as u32) < (*prog).stringssize as u32 { head.add((hash(text((*prog).strings.add(s as usize))) & mask) as usize) } else { &raw mut (*h).dynamic };
        *next.add(i) = *first;
        *first = i as u32 + 1;
        if d.is_string() {
            *bits.add(i / 32) |= 1 << (i % 32);
        }
    }
    (*h).mask = mask;
}

/// the ev_string bits of a table; null when it has no index
#[inline(always)]
pub(crate) unsafe fn string_bits<T>(table: *const T, n: usize) -> *const u32 {
    if table.is_null() {
        return core::ptr::null();
    }
    let h = table.add(n) as *const Header;
    if (*h).mask == 0 {
        return core::ptr::null();
    }
    (h.add(1) as *const u32).add((*h).mask as usize + 1 + n)
}

/// the first element with this name
#[inline(always)]
pub(crate) unsafe fn find<T: Named>(prog: *mut Prog, table: *mut T, n: i32, name: *const c_char) -> *mut T {
    if table.is_null() || n <= 0 {
        return null_mut();
    }
    let n = n as usize;
    let h = table.add(n) as *const Header;
    if (*h).mask == 0 {
        // only between a failed load and the reset
        for i in 0..n {
            if strcmp(get_string(prog, (*table.add(i)).s_name()), name) == 0 {
                return table.add(i);
            }
        }
        return null_mut();
    }
    let head = h.add(1) as *const u32;
    let next = head.add((*h).mask as usize + 1);
    let name_text = text(name);
    let strings = core::slice::from_raw_parts((*prog).strings as *const u8, (*prog).stringssize as usize + 1);
    // index + 1; 0 = none
    let mut found = *head.add((hash(name_text) & (*h).mask) as usize);
    while found != 0 {
        let at = (*table.add(found as usize - 1)).s_name() as usize;
        if strings.get(at..at + name_text.len() + 1).is_some_and(|s| s[name_text.len()] == 0 && s[..name_text.len()] == *name_text) {
            break;
        }
        found = *next.add(found as usize - 1);
    }
    let mut d = (*h).dynamic;
    while d != 0 && (found == 0 || d < found) {
        if strcmp(get_string(prog, (*table.add(d as usize - 1)).s_name()), name) == 0 {
            found = d;
            break;
        }
        d = *next.add(d as usize - 1);
    }
    if found == 0 {
        null_mut()
    } else {
        table.add(found as usize - 1)
    }
}

/// The first def at this offset. Only error messages and savegames ask, so there is no index for it.
pub(crate) unsafe fn at_ofs(table: *mut Def, n: i32, ofs: u32) -> *mut Def {
    if table.is_null() || n <= 0 {
        return null_mut();
    }
    let defs = core::slice::from_raw_parts(table, n as usize);
    let mut i = 0;
    // eight at a time without a branch per def
    for c in defs.chunks(8) {
        if c.iter().fold(false, |hit, d| hit | (d.ofs == ofs)) {
            return table.add(i + c.iter().position(|d| d.ofs == ofs).unwrap());
        }
        i += c.len();
    }
    null_mut()
}

/// PRVM_ED_FindField
///
/// # Safety
/// `prog` is a program filled by xrs_progs_load (or empty), `name` is terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_findfield(prog: *mut Prog, name: *const c_char) -> *mut Def {
    find(prog, (*prog).fielddefs, (*prog).numfielddefs, name)
}

/// PRVM_ED_FindGlobal
///
/// # Safety
/// As `xrs_progs_findfield`.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_findglobal(prog: *mut Prog, name: *const c_char) -> *mut Def {
    find(prog, (*prog).globaldefs, (*prog).numglobaldefs, name)
}

/// PRVM_ED_FindFunction
///
/// # Safety
/// As `xrs_progs_findfield`.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_findfunction(prog: *mut Prog, name: *const c_char) -> *mut Function {
    find(prog, (*prog).functions, (*prog).numfunctions, name)
}

/// PRVM_ED_FieldAtOfs
///
/// # Safety
/// As `xrs_progs_findfield`.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_fieldatofs(prog: *mut Prog, ofs: c_uint) -> *mut Def {
    at_ofs((*prog).fielddefs, (*prog).numfielddefs, ofs)
}

/// PRVM_ED_GlobalAtOfs
///
/// # Safety
/// As `xrs_progs_findfield`.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_globalatofs(prog: *mut Prog, ofs: c_uint) -> *mut Def {
    at_ofs((*prog).globaldefs, (*prog).numglobaldefs, ofs)
}
