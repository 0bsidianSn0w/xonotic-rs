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


//! The entities in a box.

use super::cells::{Cells, GRID};
use super::links::{area_of, Link, List};
use super::{Area, World};
use crate::sys::prvm_edict_t;
use crate::v4::V4;
use core::ffi::c_int;

/// the caller's list, and the edicts it gets
pub struct Found {
    list: *mut *mut prvm_edict_t,
    maxlist: c_int,
    edicts: *mut prvm_edict_t,
    max_edicts: c_int,
    /// also counts those that didn't fit into the list
    num: c_int,
}

impl Found {
    pub fn new(list: *mut *mut prvm_edict_t, maxlist: c_int, edicts: *mut prvm_edict_t, max_edicts: c_int) -> Found {
        Found { list, maxlist, edicts, max_edicts, num: 0 }
    }

    /// Adds an entity unless it is free. Returns whether the number is valid.
    #[inline(always)]
    unsafe fn add(&mut self, entitynumber: c_int) -> bool {
        if entitynumber as u32 >= self.max_edicts as u32 {
            return false;
        }
        let ent = self.edicts.add(entitynumber as usize);
        if !(*ent).free {
            if self.num < self.maxlist {
                *self.list.add(self.num as usize) = ent;
            }
            self.num += 1;
        }
        true
    }
}

struct Search {
    mins: V4,
    maxs: V4,
    marker: c_int,
    found: Found,
    /// links that were looked at
    checks: c_int,
}

impl Search {
    /// BoxesOverlap: also if they only touch, never with a NaN
    #[inline(always)]
    unsafe fn overlaps(&self, area: *const Area) -> bool {
        let mins = V4::load((&raw const (*area).mins).cast());
        let maxs = V4::load3((&raw const (*area).maxs).cast());
        // one branch, not six
        self.mins.le3(maxs) & mins.le3(self.maxs)
    }

    /// Goes through one list. Returns false if there is an invalid entity number in it.
    #[inline(always)]
    unsafe fn list<const OUTSIDE: bool>(&mut self, head: *mut List) -> bool {
        let mut node = (*head).next;
        while node != head {
            let area = area_of(node);
            let new = (*area).marker != self.marker;
            // the C counts an entity it already knows only in the grid
            self.checks = self.checks.wrapping_add((new || !OUTSIDE) as c_int);
            if new {
                (*area).marker = self.marker;
                if self.overlaps(area) && !self.found.add((*node.cast::<Link>()).entitynumber) {
                    return false;
                }
            }
            node = (*node).next;
        }
        true
    }
}

impl World {
    /// how many entities there are, -1 if there is an invalid number in a list
    #[inline(always)]
    pub(super) unsafe fn search(w: *mut World, mins: V4, maxs: V4, found: Found) -> c_int {
        (*w).stats_calls = (*w).stats_calls.wrapping_add(1);
        (*w).marker = (*w).marker.wrapping_add(1);
        let mut s = Search { mins, maxs, marker: (*w).marker, found, checks: (*w).stats_entitychecks };
        let ok = Self::search_lists(w, &mut s);
        (*w).stats_entitychecks = s.checks;
        if ok { s.found.num } else { -1 }
    }

    #[inline(always)]
    unsafe fn search_lists(w: *mut World, s: &mut Search) -> bool {
        // null in a world that never got a size; its cells have no bits set
        let outside: *mut List = (&raw mut (*w).outside).cast();
        if !(*outside).next.is_null() && !s.list::<true>(outside) {
            return false;
        }
        let cells = Cells::of_box(s.mins, s.maxs, &(*w).bias, &(*w).scale).clamped();
        if cells.x0 >= cells.x1 {
            return true;
        }
        let columns = [columns_in_word(&cells, 0), columns_in_word(&cells, 64)];
        for y in cells.y0..cells.y1 {
            let y = y as usize;
            for (word, columns) in columns.into_iter().enumerate() {
                let mut bits = (*w).used[y][word] & columns;
                while bits != 0 {
                    let x = word * 64 + bits.trailing_zeros() as usize;
                    let head = &raw mut (*w).cells[y * GRID as usize + x];
                    if (*head).next == head {
                        // whoever was here has left
                        if (*w).stale == 0 {
                            (*w).used[y][word] &= !(1 << (x % 64));
                        }
                    } else if !s.list::<false>(head) {
                        return false;
                    }
                    bits &= bits - 1;
                }
            }
        }
        true
    }
}

/// the bits of the columns x0..x1 in the word that starts at column `first`
#[inline(always)]
fn columns_in_word(cells: &Cells, first: i32) -> u64 {
    let below = |x: i32| match x - first {
        n if n <= 0 => 0,
        n if n >= 64 => !0,
        n => (1u64 << n) - 1,
    };
    below(cells.x1) & !below(cells.x0)
}
