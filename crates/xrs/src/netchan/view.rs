// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/netconn.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The view of the server list: which servers pass the masks (all AND masks, and one OR mask if there is any), and
//! in which order.

use super::address::Address;
use super::engine::*;
use super::slist::{Entry, Info, List, Mask, IDFP, MASKS, TOTAL};
use super::text::{compare_nocase, until_nul};
use core::cmp::Ordering;
use core::ffi::{c_int, c_uint};
use core::mem::MaybeUninit;
use core::ptr::null_mut;

// serverlist_maskop_t
const CONTAINS: c_int = 0;
const NOTCONTAIN: c_int = 1;
const LESSEQUAL: c_int = 2;
const LESS: c_int = 3;
const EQUAL: c_int = 4;
const GREATER: c_int = 5;
const GREATEREQUAL: c_int = 6;
const NOTEQUAL: c_int = 7;
const STARTSWITH: c_int = 8;
const NOTSTARTSWITH: c_int = 9;

// serverlist_infofield_t
const CNAME: usize = 0;
const PING: usize = 1;
const GAME: usize = 2;
const MOD: usize = 3;
const MAP: usize = 4;
const NAME: usize = 5;
const MAXPLAYERS: usize = 6;
const NUMPLAYERS: usize = 7;
const PROTOCOL: usize = 8;
const NUMBOTS: usize = 9;
const NUMHUMANS: usize = 10;
const FREESLOTS: usize = 11;
const QCSTATUS: usize = 12;
const PLAYERS: usize = 13;
const CATEGORY: usize = 14;
const ISFAVORITE: usize = 15;

// serverlist_sortflags_t
const DESCENDING: c_uint = 1;
const FAVORITES_FIRST: c_uint = 2;
const CATEGORIES_FIRST: c_uint = 4;

/// _ServerList_Entry_Compare: whether entry `ia` goes before entry `ib`
unsafe fn before(list: &List, ia: usize, ib: usize) -> bool {
    let (a, b) = (&(*list.entry(ia)).info, &(*list.entry(ib)).info);
    let flags = *list.sortflags;
    if flags & CATEGORIES_FIRST != 0 && a.category != b.category {
        return a.category.wrapping_sub(b.category) < 0;
    }
    if flags & FAVORITES_FIRST != 0 && a.isfavorite != b.isfavorite {
        return a.isfavorite;
    }
    // numbers by their difference (with the C's overflow), texts the other way round
    let number = |a: c_int, b: c_int| a.wrapping_sub(b).cmp(&0);
    let text = |a: &[u8], b: &[u8]| compare_nocase(until_nul(b), until_nul(a));
    let order = match *list.sortbyfield as usize {
        PING => number(a.ping, b.ping),
        MAXPLAYERS => number(a.maxplayers, b.maxplayers),
        NUMPLAYERS => number(a.numplayers, b.numplayers),
        NUMBOTS => number(a.numbots, b.numbots),
        NUMHUMANS => number(a.numhumans, b.numhumans),
        FREESLOTS => number(a.freeslots, b.freeslots),
        PROTOCOL => number(a.protocol, b.protocol),
        CATEGORY => number(a.category, b.category),
        ISFAVORITE => b.isfavorite.cmp(&a.isfavorite),
        CNAME => until_nul(&b.cname).cmp(until_nul(&a.cname)),
        GAME => text(&a.game, &b.game),
        MAP => text(&a.map, &b.map),
        MOD => text(&a.mod_, &b.mod_),
        NAME => text(&a.name, &b.name),
        QCSTATUS => text(&a.qcstatus, &b.qcstatus),
        _ => {
            Con_DPrint(c"_ServerList_Entry_Compare: Bad serverlist_sortbyfield!\n".as_ptr());
            Ordering::Equal
        }
    };
    match order {
        // the order of the replies, so that later ones don't shuffle the list
        Ordering::Equal => ia < ib,
        o => (o == Ordering::Greater) == (flags & DESCENDING != 0),
    }
}

/// _ServerList_CompareInt
fn test_int(a: c_int, op: c_int, b: c_int) -> bool {
    match op {
        LESS => a < b,
        LESSEQUAL => a <= b,
        EQUAL => a == b,
        GREATER => a > b,
        NOTEQUAL => a != b,
        GREATEREQUAL | CONTAINS | NOTCONTAIN | STARTSWITH | NOTSTARTSWITH => a >= b,
        _ => {
            // SAFETY: a terminated text
            unsafe { Con_DPrint(c"_ServerList_CompareInt: Bad op!\n".as_ptr()) };
            false
        }
    }
}

/// texts are compared up to this length
const LONGEST: usize = 1399;

struct Folded {
    text: MaybeUninit<[u8; LONGEST]>,
    len: usize,
}

impl Folded {
    fn new() -> Self {
        Folded { text: MaybeUninit::uninit(), len: 0 }
    }

    /// appends in lower case, false if full
    #[inline(always)]
    fn push(&mut self, c: u8) -> bool {
        if self.len == LONGEST {
            return false;
        }
        // SAFETY: len < LONGEST
        unsafe { (self.text.as_mut_ptr() as *mut u8).add(self.len).write(c.to_ascii_lowercase()) };
        self.len += 1;
        true
    }

    fn get(&self) -> &[u8] {
        // SAFETY: push wrote the first len bytes
        unsafe { core::slice::from_raw_parts(self.text.as_ptr() as *const u8, self.len) }
    }

    /// COM_StringDecolorize: without ^0 to ^9 and ^xRGB, ^^ is one ^
    fn push_decolorized(&mut self, s: &[u8]) {
        let mut i = 0;
        while let Some(&c) = s.get(i) {
            i += 1;
            if c != b'^' {
                if !self.push(c) {
                    return;
                }
                continue;
            }
            let Some(&tag) = s.get(i) else {
                self.push(b'^');
                return;
            };
            i += 1;
            match tag {
                b'0'..=b'9' => {}
                b'x' if s.len() >= i + 3 && s[i..i + 3].iter().all(u8::is_ascii_hexdigit) => i += 3,
                b'^' => {
                    if !self.push(b'^') {
                        return;
                    }
                }
                _ => {
                    if !self.push(b'^') || !self.push(tag) {
                        return;
                    }
                }
            }
        }
    }
}

/// strstr, `needle` is not empty
fn contains(text: &[u8], needle: &[u8]) -> bool {
    let Some(last) = text.len().checked_sub(needle.len()) else { return false };
    (0..=last).any(|i| text[i] == needle[0] && text[i..i + needle.len()] == *needle)
}

/// _ServerList_CompareStr: a server's text (its color codes don't count) and a mask's, both without NUL
fn test_str(a: &[u8], op: c_int, b: &[u8]) -> bool {
    let (mut fa, mut fb) = (Folded::new(), Folded::new());
    fa.push_decolorized(a);
    for &c in b {
        if !fb.push(c) {
            break;
        }
    }
    let (a, b) = (fa.get(), fb.get());
    match op {
        CONTAINS => !b.is_empty() && contains(a, b),
        NOTCONTAIN => b.is_empty() || !contains(a, b),
        STARTSWITH => !b.is_empty() && a.starts_with(b),
        NOTSTARTSWITH => b.is_empty() || !a.starts_with(b),
        LESS => a < b,
        LESSEQUAL => a <= b,
        EQUAL => a == b,
        GREATER => a > b,
        NOTEQUAL => a != b,
        GREATEREQUAL => a >= b,
        _ => {
            // SAFETY: a terminated text
            unsafe { Con_DPrint(c"_ServerList_CompareStr: Bad op!\n".as_ptr()) };
            false
        }
    }
}

/// _ServerList_Entry_Mask
fn passes(mask: &Mask, info: &Info) -> bool {
    let m = &mask.info;
    let int = |field: usize, a: c_int, b: c_int| test_int(a, mask.tests[field], b);
    // an empty mask text always passes
    let text = |field: usize, a: &[u8], b: &[u8]| b[0] == 0 || test_str(until_nul(a), mask.tests[field], until_nul(b));
    int(PING, info.ping, m.ping)
        && int(MAXPLAYERS, info.maxplayers, m.maxplayers)
        && int(NUMPLAYERS, info.numplayers, m.numplayers)
        && int(NUMBOTS, info.numbots, m.numbots)
        && int(NUMHUMANS, info.numhumans, m.numhumans)
        && int(FREESLOTS, info.freeslots, m.freeslots)
        && int(PROTOCOL, info.protocol, m.protocol)
        && text(CNAME, &info.cname, &m.cname)
        && text(GAME, &info.game, &m.game)
        && text(MOD, &info.mod_, &m.mod_)
        && text(MAP, &info.map, &m.map)
        && text(NAME, &info.name, &m.name)
        && text(QCSTATUS, &info.qcstatus, &m.qcstatus)
        && text(PLAYERS, &info.players, &m.players)
        && int(CATEGORY, info.category, m.category)
        && int(ISFAVORITE, info.isfavorite as c_int, m.isfavorite as c_int)
}

/// whether the server's address or its key is in net_slist_favorites
unsafe fn is_favorite(list: &List, entry: *const Entry) -> bool {
    let mut address = MaybeUninit::<Address>::zeroed().assume_init();
    if LHNETADDRESS_FromString(&mut address, (*entry).info.cname.as_ptr() as *const _, 26000) == 0 {
        return false;
    }
    let found = (&*list.favorites).iter().take(*list.favorite_count as usize).any(|f| address.same(f));
    let mut idfp = [0u8; IDFP];
    // asked in any case, as the C does
    let has_key = Crypto_RetrieveHostKey(&mut address, null_mut(), null_mut(), 0, idfp.as_mut_ptr() as *mut _, IDFP, null_mut(), null_mut());
    found || (has_key && (&*list.favorites_idfp).iter().take(*list.favorite_idfp_count as usize).any(|f| until_nul(f) == until_nul(&idfp)))
}

impl List {
    /// ServerList_ViewList_Insert: refreshes what depends on the user's settings, and adds the server to the view if
    /// it passes. It is not in the view yet.
    pub(super) unsafe fn insert(&self, i: usize) {
        let entry = self.entry(i);
        if !self.compatible((*entry).info.gameversion) || (*entry).info.ping == 0 {
            return;
        }
        (*entry).info.isfavorite = false;
        (*entry).info.isfavorite = is_favorite(self, entry);
        (*entry).info.category = xrs_net_slist_category(entry);

        let info = &(*entry).info;
        let active = |masks: *const [Mask; MASKS]| (&*masks).iter().take_while(|m| m.active);
        if !active(self.andmasks as _).all(|m| passes(m, info)) {
            return;
        }
        if (&*self.ormasks)[0].active && !active(self.ormasks as _).any(|m| passes(m, info)) {
            return;
        }

        let view = self.view();
        let place = if view.is_empty() || before(self, i, view[0] as usize) {
            0
        } else if !before(self, i, view[view.len() - 1] as usize) {
            view.len()
        } else {
            let (mut start, mut end) = (0, view.len() - 1);
            while end > start + 1 {
                let mid = (start + end) / 2;
                if before(self, i, view[mid] as usize) {
                    end = mid;
                } else {
                    start = mid;
                }
            }
            start + 1
        };
        // a full view loses its last server (it can't be full: it has as much room as there are servers)
        let count = (view.len() + 1).min(TOTAL);
        if place < count {
            let view = &mut (&mut *self.viewlist)[..count];
            view.copy_within(place..count - 1, place + 1);
            view[place] = i as u16;
            *self.viewcount = count as c_uint;
        }
    }

    /// ServerList_ViewList_Remove
    pub(super) unsafe fn remove(&self, i: usize) {
        if let Some(place) = self.view().iter().position(|&v| v as usize == i) {
            let count = *self.viewcount as usize;
            (&mut *self.viewlist)[..count].copy_within(place + 1.., place);
            *self.viewcount -= 1;
        }
    }
}

/// ServerList_RebuildViewList, unless paused
///
/// # Safety
/// `list` points to the engine's globals.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_rebuild(list: &List) {
    if list.paused() {
        return;
    }
    *list.viewcount = 0;
    let mut i = 0;
    while i < list.count() {
        list.insert(i);
        i += 1;
    }
}

/// ServerList_ViewList_Remove
///
/// # Safety
/// As `xrs_net_slist_rebuild`.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_remove(list: &List, i: c_uint) {
    list.remove(i as usize);
}
