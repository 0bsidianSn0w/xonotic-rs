// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002 Mathieu Olivier
// Copyright (C) 2003-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Andreas Kirsch (Black) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/netconn.c and engine/netconn.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The server list: the cache of all servers known (serverlist_cache) and the view, the sorted indices of those that
//! pass the filters. The engine owns the memory, the menu's QuakeC reads and filters it through the engine.
//!
//! Finding a server by address used to compare it with every entry, 3.7 KB apart in memory. A table of hashes of
//! their addresses beside the cache answers the same question from 8 KB in a row.

use super::address::Address;
use super::engine::*;
use super::text::{cstr, strlcpy, until_nul};
use core::ffi::{c_char, c_int, c_uint};

/// SERVERLIST_TOTALSIZE and SERVERLIST_VIEWLISTSIZE
pub const TOTAL: usize = 2048;
/// SERVERLIST_ANDMASKCOUNT and SERVERLIST_ORMASKCOUNT
pub const MASKS: usize = 16;
/// MAX_FAVORITESERVERS
pub const FAVORITES: usize = 256;
/// FP64_SIZE+1
pub const IDFP: usize = 45;

pub const PROTOCOL_DARKPLACES7: c_int = 2;

/// serverlist_info_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Info {
    pub cname: [u8; 128],
    pub cname_len: c_uint,
    /// milliseconds, 0: no reply yet or timed out
    pub ping: c_int,
    pub game: [u8; 32],
    pub game_len: c_uint,
    pub mod_: [u8; 32],
    pub mod_len: c_uint,
    pub map: [u8; 32],
    pub map_len: c_uint,
    pub name: [u8; 128],
    pub name_len: c_uint,
    pub qcstatus: [u8; 128],
    pub qcstatus_len: c_uint,
    pub players: [u8; 2800],
    pub players_len: c_uint,
    pub maxplayers: c_int,
    pub numplayers: c_int,
    pub numbots: c_int,
    pub numhumans: c_int,
    pub freeslots: c_int,
    pub protocol: c_int,
    pub gameversion: c_int,
    pub category: c_int,
    pub isfavorite: bool,
}

/// serverlist_entry_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Entry {
    pub responded: bool,
    pub querytime: f64,
    pub protocol: c_int,
    pub info: Info,
    pub line1: [u8; 128],
    pub line1_len: c_uint,
    pub line2: [u8; 128],
    pub line2_len: c_uint,
}

/// serverlist_mask_t
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mask {
    pub active: bool,
    /// an operator (view.rs) for every field
    pub tests: [c_int; 16],
    pub info: Info,
}

/// xrs_slist_t of netconn.c: where the engine keeps the list and what decides over it. All pointers are to globals,
/// so they are valid for good; the values change (QuakeC runs in between), so they are read when needed.
#[repr(C)]
pub struct List {
    cache: *const *mut Entry,
    cachecount: *mut c_uint,
    maxcachecount: *const c_uint,
    pub(super) viewcount: *mut c_uint,
    pub(super) viewlist: *mut [u16; TOTAL],
    /// hashes of the addresses in `cache`
    hashes: *mut [u32; TOTAL],
    pub(super) andmasks: *mut [Mask; MASKS],
    pub(super) ormasks: *mut [Mask; MASKS],
    pub(super) sortbyfield: *const c_int,
    pub(super) sortflags: *const c_uint,
    pub(super) favorites: *mut [Address; FAVORITES],
    pub(super) favorite_count: *mut c_uint,
    pub(super) favorites_idfp: *mut [[u8; IDFP]; FAVORITES],
    pub(super) favorite_idfp_count: *mut c_uint,
    pub(super) querykey: *const [u8; 12],
    querystage: *mut u8,
    pub(super) masterquerytime: *const f64,
    pub(super) masterreplycount: *mut c_uint,
    pub(super) serverquerycount: *mut c_uint,
    pub(super) serverreplycount: *mut c_uint,
    pub(super) consoleoutput: *mut bool,
    pub(super) realtime: *const f64,
    pub(super) dirtytime: *const f64,
    // cvars
    gameversion: *const c_int,
    gameversion_min: *const c_int,
    gameversion_max: *const c_int,
    pause: *const c_int,
    debug: *const c_int,
    developer_networking: *const c_int,
    pub(super) maxping: *const f32,
}

fn hash(name: &[u8]) -> u32 {
    name.iter().fold(0x811c9dc5, |h, &c| (h ^ c as u32).wrapping_mul(0x01000193))
}

/// Everything here needs a List whose pointers are the engine's.
impl List {
    pub unsafe fn count(&self) -> usize {
        *self.cachecount as usize
    }

    pub unsafe fn full(&self) -> bool {
        self.count() >= TOTAL
    }

    /// The entry `i`, which exists. Not checked against the count: a menu may empty the list while it is asked
    /// about an entry, and as in the C that entry is then finished with.
    #[inline]
    pub unsafe fn entry(&self, i: usize) -> *mut Entry {
        (*self.cache).add(i)
    }

    pub unsafe fn view(&self) -> &[u16] {
        &(&*self.viewlist)[..*self.viewcount as usize]
    }

    /// the entry with this address
    pub unsafe fn find(&self, name: &[u8]) -> Option<usize> {
        let h = hash(name);
        (&*self.hashes)[..self.count()].iter().enumerate().find(|&(i, &k)| k == h && until_nul(&(*self.entry(i)).info.cname) == name).map(|(i, _)| i)
    }

    /// Appends a zeroed entry with this address; the list isn't full.
    pub unsafe fn add(&self, name: &[u8], func: &core::ffi::CStr) -> &mut Entry {
        let i = self.count();
        if *self.maxcachecount as usize <= i {
            xrs_net_slist_grow();
        }
        *self.cachecount += 1;
        let entry = self.entry(i);
        core::ptr::write_bytes(entry, 0, 1);
        let entry = &mut *entry;
        entry.info.cname_len = strlcpy(&mut entry.info.cname, name, func);
        (*self.hashes)[i] = hash(until_nul(&entry.info.cname));
        entry
    }

    /// NetConn_ClientParsePacket_ServerList_PrepareQuery: adds a server to ask, unless it is known.
    /// False if the list is full.
    pub unsafe fn prepare_query(&self, protocol: c_int, name: &[u8], isfavorite: bool) -> bool {
        if self.full() {
            return false;
        }
        if self.find(name).is_none() {
            let entry = self.add(name, c"NetConn_ClientParsePacket_ServerList_PrepareQuery");
            entry.protocol = protocol;
            entry.info.isfavorite = isfavorite;
            *self.serverquerycount += 1;
        }
        true
    }

    /// whether the game data of a server fits ours
    pub unsafe fn compatible(&self, version: c_int) -> bool {
        let (min, max) = (*self.gameversion_min, *self.gameversion_max);
        version == *self.gameversion || (min >= 0 && max >= 0 && min <= version && max >= version)
    }

    pub unsafe fn paused(&self) -> bool {
        *self.pause != 0
    }

    pub unsafe fn debug(&self) -> bool {
        *self.debug != 0
    }

    pub unsafe fn consoleoutput(&self) -> bool {
        *self.consoleoutput
    }

    /// whether to print each server asked
    pub unsafe fn verbose(&self) -> bool {
        self.consoleoutput() && *self.developer_networking != 0
    }

    pub unsafe fn querystage(&self) -> &mut u8 {
        &mut *self.querystage
    }

    pub unsafe fn count_master_reply(&self) {
        *self.masterreplycount += 1;
    }
}

/// for printing a text the engine terminated
pub fn chars(s: &[u8]) -> *const c_char {
    s.as_ptr() as *const c_char
}

/// `List::prepare_query`, for the favorites
///
/// # Safety
/// `list` points to the engine's globals, `address` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_net_slist_add(list: &List, protocol: c_int, address: *const c_char, isfavorite: bool) -> bool {
    list.prepare_query(protocol, cstr(address), isfavorite)
}
