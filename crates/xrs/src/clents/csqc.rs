// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_ents_csqc.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! CSQC entities: those with a SendEntity function, which writes the update itself. The server tracks which ones a
//! client has (its scope), and which parts it hasn't been sent (24 SendFlags bits). It logs both for each frame, so
//! that what was in a lost packet is sent again.

use super::write::{append, Writer};
use super::*;

const FRAMES: usize = 256;
const PER_FRAME: usize = 256;

/// a removal is scheduled (never with WANTUPDATE)
const WANTREMOVE: u8 = 1;
const WANTUPDATE: u8 = 2;
const WANTSEND: u8 = WANTREMOVE | WANTUPDATE;
/// sent at some time
const EXISTED_ONCE: u8 = 4;
/// the client has it, so it needs to be removed
const ASSUMED_EXISTING: u8 = 8;
/// a SendFlags value for everything
const ALL: c_uint = 0xffffff;

/// `csqcentityframedb_t`: what was in a frame; the flags are -1 for a removal
#[repr(C)]
pub struct CsqcFrame {
    pub framenum: c_int,
    pub num: c_int,
    pub entno: [u16; PER_FRAME],
    pub sendflags: [c_int; PER_FRAME],
}
const _: () = assert!(core::mem::size_of::<CsqcFrame>() == 1544);

/// `xrs_entcsqc_t`: the state of one client, and what else is needed of the server
#[repr(C)]
pub struct CsqcClient {
    pub prog: *const prvm_prog_t,
    /// a ring, the oldest is at history_next
    pub history: *mut [CsqcFrame; FRAMES],
    pub history_next: *mut c_int,
    /// the frame since which the history is complete, -1 for none
    pub lastreset: *mut c_int,
    /// how many entities have been in use
    pub numedicts: *mut c_int,
    /// of each entity, MAX_EDICTS each
    pub scope: *mut u8,
    pub sendflags: *mut c_uint,
    /// MAX_EDICTS ints that are free to use
    pub scratch: *mut c_int,
    pub maxclients: c_int,
    pub developer: c_int,
    pub randomize_order: bool,
}
const _: () = assert!(core::mem::size_of::<CsqcClient>() == 80);

/// EntityFrameCSQC_LostAllFrames: everything the client ever got is sent again
unsafe fn lost_all(c: &CsqcClient) {
    for i in 0..(*c.numedicts).max(0) as usize {
        let scope = c.scope.add(i);
        if *scope & EXISTED_ONCE != 0 {
            // ASSUMED_EXISTING stays, for the removal if SendEntity rejects it
            *c.sendflags.add(i) |= ALL;
            if !has_sendentity(c.prog, i as c_int) {
                *scope |= ASSUMED_EXISTING; // removes it
            }
        }
    }
}

/// EntityFrameCSQC_LostFrame: what frame `framenum` had is sent again, unless a later frame had it, too
///
/// # Safety
/// `c` is filled in from the server and a client.
#[no_mangle]
pub unsafe extern "C" fn xrs_entcsqc_lost(c: *const CsqcClient, framenum: c_int) {
    let c = &*c;
    let lastreset = *c.lastreset;
    if lastreset < 0 || framenum < lastreset {
        return; // all of that has been sent again already
    }
    let history = &*c.history;
    let first = *c.history_next as usize % FRAMES;
    let mut older = false;
    let mut found = None;
    for j in 0..FRAMES {
        let f = history[(first + j) % FRAMES].framenum;
        if f == framenum && f >= 0 {
            found = Some(j);
            break;
        }
        older |= f >= 0 && f < framenum;
    }
    let Some(lost) = found else {
        // a frame without any CSQC entities, unless it is from before the history starts
        if !older {
            xrs_ents_dprintf(c"CSQC entity DB: lost a frame too early to do any handling (resending ALL)...\n".as_ptr());
            xrs_ents_dprintf(c"Lost frame = %d\n".as_ptr(), framenum);
            xrs_ents_dprintf(c"Entity DB = %d to %d\n".as_ptr(), history[first].framenum, history[(first + FRAMES - 1) % FRAMES].framenum);
            lost_all(c);
            *c.lastreset = -1;
        }
        return;
    };

    // (entities from numedicts on don't matter, as nothing is done with them below)
    let recover = core::slice::from_raw_parts_mut(c.scratch, (*c.numedicts).clamp(0, MAX_EDICTS) as usize);
    recover.fill(0);
    for j in lost..FRAMES {
        let d = &history[(first + j) % FRAMES];
        if d.framenum < 0 {
            continue; // taken back
        }
        if d.framenum < framenum {
            xrs_ents_printf(c"CSQC entity DB encountered a frame from the past when recovering from PL...?\n".as_ptr());
            continue;
        }
        let n = d.num.clamp(0, PER_FRAME as c_int) as usize;
        for (&ent, &flags) in d.entno[..n].iter().zip(&d.sendflags[..n]) {
            let r = recover.get_mut(ent as usize);
            if d.framenum == framenum {
                if let Some(r) = r {
                    *r |= if flags < 0 { -1 } else { flags };
                }
            } else if flags < 0 {
                // removed since, which will be handled when that frame is lost (the rest of this one isn't looked at,
                // so that more than needed is sent again)
                if let Some(r) = r {
                    *r = 0;
                }
                break;
            } else if let Some(r) = r {
                *r &= !flags;
            }
        }
    }
    for (i, &r) in recover.iter().enumerate() {
        if r < 0 {
            *c.scope.add(i) |= ASSUMED_EXISTING; // removes it
        } else {
            *c.sendflags.add(i) |= r as c_uint;
        }
    }
}

/// The first entity in `at..end` whose scope has a WANTSEND bit, or `end`.
#[inline(always)]
unsafe fn next_wanted(scope: *const u8, mut at: usize, end: usize) -> usize {
    const EIGHT: u64 = u64::from_ne_bytes([WANTSEND; 8]);
    while at < end {
        if end - at >= 8 && (scope.add(at) as *const u64).read_unaligned() & EIGHT == 0 {
            at += 8;
        } else if *scope.add(at) & WANTSEND == 0 {
            at += 1;
        } else {
            return at;
        }
    }
    end
}

/// entities the client shouldn't have: removes those that it has
#[inline(always)]
unsafe fn out_of_scope(c: &CsqcClient, from: usize, to: usize) {
    if from >= to {
        return;
    }
    for s in core::slice::from_raw_parts_mut(c.scope.add(from), to - from) {
        *s = *s & !WANTSEND | u8::from(*s & ASSUMED_EXISTING != 0) * WANTREMOVE;
    }
    core::slice::from_raw_parts_mut(c.sendflags.add(from), to - from).fill(ALL);
}

/// The frame being written.
struct Frame<'a> {
    c: &'a CsqcClient,
    msg: *mut sizebuf_t,
    maxsize: c_int,
    /// this frame in the history
    log: *mut CsqcFrame,
    /// svc_csqcentities is in the message
    started: bool,
}

impl Frame<'_> {
    unsafe fn log(&mut self, number: usize, flags: c_int) {
        let n = (*self.log).num as usize;
        (*self.log).entno[n] = number as u16;
        (*self.log).sendflags[n] = flags;
        (*self.log).num += 1;
        self.started = true;
    }
    unsafe fn full(&self) -> bool {
        (*self.log).num as usize >= PER_FRAME
    }
    /// no room for another update
    unsafe fn no_room(&self) -> bool {
        (*self.msg).cursize + 17 >= self.maxsize
    }

    /// The removals; None if there was no room for all, else how many updates of other entities than players wait.
    unsafe fn removals(&mut self, end: usize) -> Option<c_int> {
        let c = self.c;
        let mut waiting = 0;
        let mut number = 1;
        loop {
            number = next_wanted(c.scope, number, end);
            if number >= end {
                return Some(waiting);
            }
            if self.full() {
                return None;
            }
            let scope = c.scope.add(number);
            if *scope & WANTREMOVE != 0 {
                let msg = &mut *self.msg;
                if !self.started {
                    Writer::<false> { sb: msg }.byte(SVC_CSQCENTITIES);
                }
                let start = msg.cursize;
                Writer::<false> { sb: msg }.short(number as u16 | 0x8000);
                *scope &= !(WANTSEND | ASSUMED_EXISTING);
                *c.sendflags.add(number) = ALL; // for when it comes back
                self.log(number, -1);
                sent(c.developer, &*self.msg, start, number as c_int, 0);
                if self.no_room() {
                    return None;
                }
            } else if *c.sendflags.add(number) != 0 && number as c_int > c.maxclients {
                waiting += 1;
            }
            number += 1;
        }
    }

    /// The `n`th waiting update of an entity after the players.
    unsafe fn nth_waiting(&self, mut n: c_int, end: usize) -> usize {
        let players = self.c.maxclients.max(0) as usize;
        let mut number = players + 1;
        loop {
            number = next_wanted(self.c.scope, number, end);
            if number >= end {
                return players + 1;
            }
            if *self.c.scope.add(number) & WANTREMOVE == 0 && *self.c.sendflags.add(number) != 0 {
                if n == 0 {
                    return number;
                }
                n -= 1;
            }
            number += 1;
        }
    }

    /// The updates of the entities in `from..to`; false if there is no room for more.
    unsafe fn updates(&mut self, from: usize, to: usize) -> bool {
        let c = self.c;
        let msg = self.msg;
        let mut number = from;
        loop {
            number = next_wanted(c.scope, number, to);
            if number >= to {
                return true;
            }
            if self.full() {
                return false;
            }
            if !self.update(number) {
                return false;
            }
            debug_assert!((*msg).cursize >= 0);
            number += 1;
        }
    }

    /// The update of one entity; false if there is no room for more.
    unsafe fn update(&mut self, number: usize) -> bool {
        let c = self.c;
        let msg = self.msg;
        let scope = c.scope.add(number);
        let unsent = c.sendflags.add(number);
        if *scope & WANTREMOVE != 0 || *unsent == 0 {
            return true;
        }
        // all of a new entity
        let flags = if *scope & ASSUMED_EXISTING != 0 { *unsent } else { ALL } as c_int;
        let before = (*msg).cursize;
        if has_sendentity(c.prog, number as c_int) {
            if !self.started {
                Writer::<false> { sb: &mut *msg }.byte(SVC_CSQCENTITIES);
            }
            let start = (*msg).cursize;
            Writer::<false> { sb: &mut *msg }.short(number as u16);
            // the QuakeC writes to the message
            (*msg).allowoverflow = true;
            let send = xrs_ents_sendentity(number as c_int, flags);
            (*msg).allowoverflow = false;
            if !send {
                // it doesn't want this client to have the entity
                *unsent = 0;
                (*msg).overflowed = false;
                if *scope & ASSUMED_EXISTING != 0 {
                    (*msg).cursize = start;
                    append(&mut *msg, &(number as u16 | 0x8000).to_le_bytes());
                    *scope &= !(WANTSEND | ASSUMED_EXISTING);
                    self.log(number, -1);
                    sent(c.developer, &*msg, start, number as c_int, 0);
                    return !self.no_room();
                }
                (*msg).cursize = before;
                *scope &= !WANTSEND;
                return true;
            }
            if (*msg).cursize + 2 <= self.maxsize {
                *unsent = 0;
                *scope = *scope & !WANTSEND | EXISTED_ONCE | ASSUMED_EXISTING;
                self.log(number, flags);
                sent(c.developer, &*msg, start, number as c_int, flags as c_uint);
                return !self.no_room();
            }
        }
        // too big for what is left of this packet: next time
        (*msg).cursize = before;
        (*msg).overflowed = false;
        true
    }

    unsafe fn entities(&mut self) {
        let c = self.c;
        let end = (*c.numedicts).max(1) as usize;
        let Some(waiting) = self.removals(end) else { return };
        // The players come first. The rest starts at a random one, so that all get their turn when there isn't room.
        let rest = c.maxclients.max(0) as usize + 1;
        let split = if c.randomize_order && waiting > 0 {
            let n = rand() % waiting;
            if self.full() {
                return;
            }
            self.nth_waiting(n, end)
        } else {
            rest
        };
        if self.updates(1, rest.min(end)) && self.updates(split, end) {
            self.updates(rest, split.min(end));
        }
    }
}

extern "C" {
    fn rand() -> c_int;
}

/// EntityFrameCSQC_WriteFrame: `numbers` are the CSQC entities the client should have, in order. Whether anything was
/// written.
///
/// # Safety
/// `c` is filled in from the server and a client; `msg` is a valid buffer (see `get_space`), the one that the
/// QuakeC writes to; `numbers` has `numnumbers` entity numbers in rising order.
#[no_mangle]
pub unsafe extern "C" fn xrs_entcsqc_write(c: *const CsqcClient, msg: *mut sizebuf_t, maxsize: c_int, numnumbers: c_int, numbers: *const u16, framenum: c_int) -> bool {
    let c = &*c;
    // the next in the history (EntityFrameCSQC_AllocFrame)
    let slot = *c.history_next as usize % FRAMES;
    *c.history_next = ((slot + 1) % FRAMES) as c_int;
    let log = core::ptr::addr_of_mut!((*c.history)[slot]);
    (*log).framenum = framenum;
    (*log).num = 0;
    if *c.lastreset < 0 {
        *c.lastreset = framenum;
    }
    // room for an empty svc_entities, from which the client's acknowledgement comes, and at least one update
    let maxsize = maxsize - 24;
    if (*msg).cursize + 32 >= maxsize {
        return false;
    }
    *c.numedicts = (*c.numedicts).max((*c.prog).num_edicts);

    let mut number = 1;
    for i in 0..numnumbers.max(0) as usize {
        let end = *numbers.add(i) as usize;
        out_of_scope(c, number, end);
        number = number.max(end);
        if has_sendentity(c.prog, number as c_int) {
            let scope = c.scope.add(number);
            *scope = *scope & !WANTSEND | WANTUPDATE;
        } else {
            out_of_scope(c, number, number + 1);
        }
        number += 1;
    }
    out_of_scope(c, number, (*c.numedicts).max(0) as usize);

    let mut frame = Frame { c, msg, maxsize, log, started: false };
    frame.entities();
    let started = frame.started;
    if started {
        Writer::<false> { sb: &mut *msg }.short(0);
    }
    if (*log).num == 0 {
        // leaves more room for others in the history (EntityFrameCSQC_DeallocFrame)
        (*log).framenum = -1;
        *c.history_next = slot as c_int;
    }
    started
}
