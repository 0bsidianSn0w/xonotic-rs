// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/world.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.


//! The lists of the grid: circular and doubly linked, a list's head is one of its nodes.

use super::cells::{Cells, GRID};
use super::{xrs_world_unlink, Area, World, CELLS, MAX_LINKS};
use core::ffi::c_int;
use core::mem::{offset_of, size_of};
use core::ptr::null_mut;

/// llist_t; the head of a cell's list is only this
#[repr(C)]
pub struct List {
    pub prev: *mut List,
    pub next: *mut List,
}

/// link_t: the node by which an entity is in a list
#[repr(C)]
pub struct Link {
    pub list: List,
    pub entitynumber: c_int,
    /// how many bytes this is behind the start of its `Area` (set when it is linked)
    area: c_int,
}

/// the entity whose node this is
/// # Safety
/// `node` is a linked node, not a head
#[inline(always)]
pub unsafe fn area_of(node: *mut List) -> *mut Area {
    node.byte_sub((*node.cast::<Link>()).area as usize).cast()
}

#[inline(always)]
pub unsafe fn is_linked(link: *const Link) -> bool {
    !(*link).list.prev.is_null()
}

#[inline(always)]
pub unsafe fn remove(link: *mut Link) {
    let List { prev, next } = core::ptr::read(&raw const (*link).list);
    (*next).prev = prev;
    (*prev).next = next;
    (*link).list = List { prev: null_mut(), next: null_mut() };
}

/// makes `head` an empty list
unsafe fn clear(head: *mut List) {
    (*head).prev = head;
    (*head).next = head;
}

/// adds an entity's link number `slot` at the end of a list
#[inline(always)]
unsafe fn append(head: *mut List, area: *mut Area, slot: usize, entitynumber: c_int) {
    // a world that never got a size (the C crashes)
    if (*head).prev.is_null() {
        clear(head);
    }
    let link = &raw mut (*area).links[slot];
    let (node, last) = (link.cast::<List>(), (*head).prev);
    (*link).entitynumber = entitynumber;
    (*link).area = (offset_of!(Area, links) + slot * size_of::<Link>()) as c_int;
    (*head).prev = node;
    (*node).next = head;
    (*node).prev = last;
    (*last).next = node;
}

impl World {
    /// Empties all lists.
    ///
    /// Entities that are still linked keep their links, as in the C, and when one of them is unlinked later its old
    /// neighbours can get back into a list. No bit says so, so from then on all cells count as used. The engine only
    /// sets the size of a world without entities.
    pub(super) unsafe fn reset(w: *mut World) {
        let mut linked = false;
        for i in 0..=CELLS {
            let head = if i < CELLS { &raw mut (*w).cells[i] } else { (&raw mut (*w).outside).cast() };
            linked |= !(*head).next.is_null() && (*head).next != head;
            clear(head);
        }
        (*w).outside.entitynumber = 0;
        if linked {
            (*w).stale = 1;
        }
        let all = if (*w).stale != 0 { !0 } else { 0 };
        (*w).used = [[all; 2]; GRID as usize];
    }

    /// adds an entity that isn't linked to the lists of its cells
    #[inline(always)]
    pub(super) unsafe fn link(w: *mut World, area: *mut Area, entitynumber: c_int, cells: &Cells) {
        if !cells.fit(MAX_LINKS as i32) {
            return append((&raw mut (*w).outside).cast(), area, 0, entitynumber);
        }
        let mut slot = 0;
        for y in cells.y0..cells.y1 {
            for x in cells.x0..cells.x1 {
                // fit() has checked the ends, an inverted box has no cells
                let (x, y) = (x as usize, y as usize);
                (*w).used[y][x / 64] |= 1 << (x % 64);
                append(&raw mut (*w).cells[y * GRID as usize + x], area, slot, entitynumber);
                slot += 1;
            }
        }
    }

    pub(super) unsafe fn unlink_all(w: *mut World) {
        unlink_list((&raw mut (*w).outside).cast());
        for y in 0..GRID as usize {
            for word in 0..2 {
                let mut bits = (*w).used[y][word];
                while bits != 0 {
                    let x = word * 64 + bits.trailing_zeros() as usize;
                    unlink_list(&raw mut (*w).cells[y * GRID as usize + x]);
                    bits &= bits - 1;
                }
                if (*w).stale == 0 {
                    (*w).used[y][word] = 0;
                }
            }
        }
    }
}

/// unlinks the entities of a list, also from their other lists
unsafe fn unlink_list(head: *mut List) {
    while !(*head).next.is_null() && (*head).next != head {
        xrs_world_unlink(area_of((*head).next));
    }
}
