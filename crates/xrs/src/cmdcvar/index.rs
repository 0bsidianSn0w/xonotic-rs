// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk), bones_was_here and EvilTypeGuy
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cmd.c and engine/common.c (dp_ustr2stp) of DarkPlaces; the original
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

//! A hash index over the lists of aliases and of the engine's commands. Every command that runs is looked up in both,
//! ignoring case; the C went through the lists each time. The lists stay as they are, sorted by strcmp, and the index
//! knows the first element for each name. Whoever adds to a list says so with `added`, whoever removes with
//! `removed`; the index is then made again at the next lookup.

use super::find::first_match;
use super::types::{Alias, Function};
use core::ffi::c_char;
use core::ptr::{addr_of, null_mut};

/// an element of a sorted list
pub(super) trait Named {
    unsafe fn name(this: *const Self) -> *const c_char;
    unsafe fn next(this: *const Self) -> *mut Self;
}
impl Named for Function {
    #[inline(always)]
    unsafe fn name(this: *const Self) -> *const c_char {
        (*this).name
    }
    #[inline(always)]
    unsafe fn next(this: *const Self) -> *mut Self {
        (*this).next
    }
}
impl Named for Alias {
    #[inline(always)]
    unsafe fn name(this: *const Self) -> *const c_char {
        addr_of!((*this).name) as *const c_char
    }
    #[inline(always)]
    unsafe fn next(this: *const Self) -> *mut Self {
        (*this).next
    }
}

/// of a name without its case, with its length in the low bits
#[inline]
unsafe fn hash(name: *const c_char) -> u32 {
    let mut h = 0x811c9dc5u32;
    let mut p = name as *const u8;
    while *p != 0 {
        h = (h ^ (*p).to_ascii_lowercase() as u32).wrapping_mul(0x01000193);
        p = p.add(1);
    }
    h ^ (h >> 15)
}

struct Slot<T> {
    hash: u32,
    /// null: a free slot
    item: *mut T,
}

/// the index of one list
pub(super) struct Index<T> {
    /// identifies the list
    owner: *const (),
    /// a power of two, at most half of them used; empty: to be made
    slots: Vec<Slot<T>>,
    used: usize,
}

impl<T: Named> Index<T> {
    pub const fn new() -> Self {
        Index { owner: core::ptr::null(), slots: Vec::new(), used: 0 }
    }

    /// The first element of the sorted list `head` with this name, ignoring case; null if there is none.
    ///
    /// # Safety
    /// `head` is the list of `owner`, all changes of which were told, `name` is NUL-terminated.
    #[inline]
    pub unsafe fn find(&mut self, owner: *const (), head: *mut T, name: *const c_char) -> *mut T {
        if self.owner != owner || self.slots.is_empty() {
            self.build(owner, head);
        }
        self.slots[self.place(hash(name), name)].item
    }

    /// the slot with this name, or the free one where it belongs
    #[inline]
    unsafe fn place(&self, hash: u32, name: *const c_char) -> usize {
        let mask = self.slots.len() - 1;
        let mut i = hash as usize & mask;
        loop {
            let s = &self.slots[i];
            if s.item.is_null() || (s.hash == hash && first_match(T::name(s.item), name)) {
                return i;
            }
            i = (i + 1) & mask;
        }
    }

    unsafe fn build(&mut self, owner: *const (), head: *mut T) {
        self.owner = owner;
        self.resize(64);
        let mut item = head;
        while !item.is_null() {
            self.insert(item);
            item = T::next(item);
        }
    }

    unsafe fn resize(&mut self, size: usize) {
        let empty = (0..size).map(|_| Slot { hash: 0, item: null_mut() }).collect();
        let old = core::mem::replace(&mut self.slots, empty);
        self.used = 0;
        for s in old {
            if !s.item.is_null() {
                self.insert(s.item);
            }
        }
    }

    unsafe fn insert(&mut self, item: *mut T) {
        let name = T::name(item);
        let hash = hash(name);
        let i = self.place(hash, name);
        let slot = &mut self.slots[i];
        if slot.item.is_null() {
            *slot = Slot { hash, item };
            self.used += 1;
            if self.used * 2 > self.slots.len() {
                self.resize(self.slots.len() * 2);
            }
        } else if super::engine::libc::strcmp(name, T::name(slot.item)) < 0 {
            // the same name in another case, which comes first in the list
            slot.item = item;
        }
    }

    /// `item` is in the list of `owner` now. Of equal names a new one must come first.
    ///
    /// # Safety
    /// As `find`.
    pub unsafe fn added(&mut self, owner: *const (), item: *mut T) {
        if self.owner != owner || self.slots.is_empty() {
            return; // will be made when it is needed
        }
        let name = T::name(item);
        let i = self.place(hash(name), name);
        let first = self.slots[i].item;
        if !first.is_null() && super::engine::libc::strcmp(name, T::name(first)) == 0 {
            self.slots[i].item = item;
        } else {
            self.insert(item);
        }
    }

    /// something is not in the list any more, or it is another list
    pub fn removed(&mut self) {
        self.slots.clear();
    }
}

/// the commands of cmd_local; the few of cmd_serverfromclient are found without
pub(super) static mut FUNCTIONS: Index<Function> = Index::new();
/// the aliases of cmd_local (cmd_serverfromclient has none)
pub(super) static mut ALIASES: Index<Alias> = Index::new();

/// Cmd_Init: all lists are empty
///
/// # Safety
/// On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_cmd_init_index() {
    (*core::ptr::addr_of_mut!(FUNCTIONS)).removed();
    (*core::ptr::addr_of_mut!(ALIASES)).removed();
}
