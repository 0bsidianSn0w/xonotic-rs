// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/com_ents4.c, cl_ents4.c and sv_ents4.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! DP4: updates go round all entities, as far as a packet has room. Each side keeps the states of the last
//! acknowledged frame (the reference) and those that each later frame changed (the commits).

use super::lerp::move_states;
use super::read::read_update;
use super::write::{append, scratch, write_update, Writer};
use super::*;
use crate::msg::read::short;
use core::ptr::null_mut;

/// EntityFrame4_GetReferenceEntity
#[inline(always)]
unsafe fn reference(d: *mut entityframe4_database_t, number: c_int) -> *mut entity_state_t {
    if (*d).maxreferenceentities <= number {
        return EntityFrame4_GetReferenceEntity(d, number);
    }
    (*d).referenceentity.offset(number as isize)
}

/// EntityFrame4_AddCommitEntity
#[inline(always)]
unsafe fn commit(d: *mut entityframe4_database_t, s: *const entity_state_t) {
    let c = (*d).currentcommit;
    if (*c).maxentities <= (*c).numentities {
        return EntityFrame4_AddCommitEntity(d, s);
    }
    *(*c).entity.offset((*c).numentities as isize) = *s;
    (*c).numentities += 1;
}

unsafe fn clear_reference(d: *mut entityframe4_database_t) {
    (*d).referenceframenum = -1;
    for i in 0..(*d).maxreferenceentities.max(0) as usize {
        *(*d).referenceentity.add(i) = DEFAULT;
    }
    (*d).commit.iter_mut().for_each(|c| c.numentities = 0);
}

/// EntityFrame4_ResetDatabase
///
/// # Safety
/// `d` is a database.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe4_reset(d: *mut entityframe4_database_t) {
    clear_reference(d);
}

/// the frame numbers of the commits in use
unsafe fn print_commits(d: *const entityframe4_database_t) {
    for c in (*d).commit.iter().filter(|c| c.numentities != 0) {
        xrs_ents_printf(c" %i".as_ptr(), c.framenum);
    }
}

/// EntityFrame4_AckFrame: moves the reference to `framenum`; false if that isn't known
///
/// # Safety
/// `d` is a database.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe4_ack(d: *mut entityframe4_database_t, framenum: c_int, developer: c_int) -> c_int {
    let mut found = false;
    if framenum == -1 {
        clear_reference(d);
        found = true;
    } else if (*d).referenceframenum == framenum {
        found = true;
    } else {
        for i in 0..(*d).commit.len() {
            let c = core::ptr::addr_of_mut!((*d).commit[i]);
            if (*c).numentities == 0 || (*c).framenum > framenum {
                continue;
            }
            if (*c).framenum == framenum {
                found = true;
                (*d).referenceframenum = framenum;
                for j in 0..(*c).numentities as usize {
                    let e = &*(*c).entity.add(j);
                    let s = reference(d, e.number as c_int);
                    if developer >= 3 && e.active != (*s).active {
                        let f = if e.active == ACTIVE_NETWORK { c"commit entity %i has become active (modelindex %i)\n" } else { c"commit entity %i has become inactive (modelindex %i)\n" };
                        xrs_ents_printf(f.as_ptr(), e.number as c_int, e.modelindex as c_int);
                    }
                    *s = *e;
                }
            }
            (*c).numentities = 0;
        }
    }
    if developer >= 1 {
        xrs_ents_printf(c"ack ref:%i database updated to: ref:%i commits:".as_ptr(), framenum, (*d).referenceframenum);
        print_commits(d);
        xrs_ents_printf(c"\n".as_ptr());
    }
    found as c_int
}

/// EntityFrame4_CL_ReadFrame after the header: the frame this one is against, its number, and where it starts
///
/// # Safety
/// `cl` is the client's state, with a database; `msg` is a valid message (see `take`); `enumber` is 16 bits.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe4_read(cl: *mut client_state_t, msg: *mut sizebuf_t, protocol: Protocol, developer: c_int, referenceframenum: c_int, framenum: c_int, mut enumber: c_int) {
    let msg = &mut *msg;
    let d = (*cl).entitydatabase4;
    if developer >= 10 {
        xrs_ents_printf(c"recv svc_entities num:%i ref:%i database: ref:%i commits:".as_ptr(), framenum, referenceframenum, (*d).referenceframenum);
        print_commits(d);
        xrs_ents_printf(c"\n".as_ptr());
    }
    // a frame that can't be decoded is still read to its end
    let mut skip = false;
    if xrs_entframe4_ack(d, referenceframenum, developer) == 0 {
        xrs_ents_printf(c"EntityFrame4_CL_ReadFrame: reference frame invalid (VERY BAD ERROR), this update will be skipped\n".as_ptr());
        skip = true;
    }
    // the last free commit; the others get the number as well
    (*d).currentcommit = null_mut();
    for i in 0..(*d).commit.len() {
        let c = core::ptr::addr_of_mut!((*d).commit[i]);
        if (*c).numentities == 0 {
            (*d).currentcommit = c;
            (*c).framenum = framenum;
        }
    }
    if (*d).currentcommit.is_null() {
        xrs_ents_printf(c"EntityFrame4_CL_ReadFrame: error while decoding frame %i: database full, reading but not storing this update\n".as_ptr(), framenum);
        skip = true;
    }
    let mut done = false;
    while !done && !msg.badread {
        let mut n = short(msg) as u16;
        if n == 0x8000 {
            // no more changes, only the number up to which the rest is unchanged
            done = true;
            n = short(msg) as u16;
        }
        let cnumber = (n & 0x7fff) as c_int;
        let remove = n & 0x8000 != 0;
        if !remove {
            ensure_entity(cl, cnumber);
        }
        // the unchanged ones since the last, then this one
        while enumber < cnumber + !done as c_int {
            let changed = enumber == cnumber;
            if skip || enumber >= (*cl).num_entities {
                if changed && !remove {
                    // (the C reads this into a state that it leaves uninitialized, and so the format of the origin
                    // is up to chance when the update doesn't come with the flags)
                    let mut unused = DEFAULT;
                    read_update(&mut unused, msg, protocol, developer);
                }
                enumber += 1;
                continue;
            }
            let ent = (*cl).entities.offset(enumber as isize);
            (*ent).state_previous = (*ent).state_current;
            let s = &mut (*ent).state_current;
            *s = *reference(d, enumber);
            if !changed {
                if developer >= 4 {
                    xrs_ents_printf(c"entity %i: copy\n".as_ptr(), enumber);
                }
            } else if remove {
                if developer >= 2 {
                    xrs_ents_printf(c"entity %i: remove\n".as_ptr(), enumber);
                }
                *s = DEFAULT;
            } else {
                if developer >= 2 {
                    xrs_ents_printf(c"entity %i: update\n".as_ptr(), enumber);
                }
                s.active = ACTIVE_NETWORK;
                read_update(s, msg, protocol, developer);
            }
            let active = s.active == ACTIVE_NETWORK;
            *(*cl).entities_active.offset(enumber as isize) = active as u8;
            s.time = (*cl).mtime[0];
            s.number = enumber as u16;
            if active {
                move_states(cl, ent);
            }
            commit(d, &(*ent).state_current);
            if developer >= 2 {
                print_activity(ent, enumber);
            }
            enumber += 1;
        }
    }
    (*d).currentcommit = null_mut();
    if skip {
        clear_reference(d);
    }
}

/// developer_networkentities 2: an entity that came or went
#[cold]
#[inline(never)]
pub(super) unsafe fn print_activity(ent: *const entity_t, number: c_int) {
    let (now, before) = ((*ent).state_current.active, (*ent).state_previous.active);
    if now == before {
        return;
    }
    if now == ACTIVE_NETWORK {
        xrs_ents_printf(c"entity #%i has become active\n".as_ptr(), number);
    } else if before != ACTIVE_NOT {
        xrs_ents_printf(c"entity #%i has become inactive\n".as_ptr(), number);
    }
}

/// EntityFrame4_WriteFrame: false if there was no room for anything
///
/// # Safety
/// `msg` is a valid buffer (see `get_space`), `d` a database, `states` has `numstates` pointers to states sorted by
/// number, `prog` is the server's program.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe4_write(
    msg: *mut sizebuf_t,
    maxsize: c_int,
    d: *mut entityframe4_database_t,
    numstates: c_int,
    states: *const *const entity_state_t,
    prog: *const prvm_prog_t,
    protocol: Protocol,
    developer: c_int,
) -> bool {
    let msg = &mut *msg;
    let states = state_list(states, numstates);
    if msg.cursize + 24 > maxsize {
        return false;
    }
    let Some(i) = (*d).commit.iter().position(|c| c.numentities == 0) else { return false };
    let current = core::ptr::addr_of_mut!((*d).commit[i]);
    (*d).currentcommit = current;
    (*d).latestframenumber = (*d).latestframenumber.wrapping_add(1);
    (*current).framenum = (*d).latestframenumber;
    let mut w = Writer::<false> { sb: msg };
    w.byte(SVC_ENTITIES);
    w.long((*d).referenceframenum);
    w.long((*current).framenum);
    if developer >= 10 {
        xrs_ents_printf(c"send svc_entities num:%i ref:%i (database: ref:%i commits:".as_ptr(), (*current).framenum, (*d).referenceframenum, (*d).referenceframenum);
        print_commits(d);
        xrs_ents_printf(c")\n".as_ptr());
    }
    let max_edicts = (*prog).max_edicts;
    let start = if (*d).currententitynumber >= max_edicts { 1 } else { (*d).currententitynumber.min(max_edicts - 1).max(1) };
    w.short(start as u16);
    let mut data = [0u8; 128];
    let mut buf = scratch(&mut data);
    let mut inactive = DEFAULT;
    let mut left = states;
    let mut n = start;
    while n < max_edicts {
        if has_sendentity(prog, n) {
            n += 1;
            continue;
        }
        let old = reference(d, n);
        while left.first().is_some_and(|s| (s.number as c_int) < n) {
            left = &left[1..];
        }
        buf.cursize = 0;
        // (past the last state the C looks at one more pointer, which it hasn't set)
        let s = match left.first() {
            Some(&s) if s.number as c_int == n => {
                write_update(s, &mut buf, &*old, protocol, developer);
                s
            }
            _ => {
                inactive.number = n as u16;
                if (*old).active == ACTIVE_NETWORK {
                    Writer::<false> { sb: &mut buf }.short(n as u16 | 0x8000);
                }
                &inactive
            }
        };
        // no more room: this is where the next frame goes on
        if msg.cursize + buf.cursize > maxsize - 4 {
            break;
        }
        commit(d, s);
        if buf.cursize != 0 {
            append(msg, core::slice::from_raw_parts(buf.data, buf.cursize as usize));
        }
        n += 1;
    }
    (*d).currententitynumber = n;
    // the end, and the entity it is at
    let mut w = Writer::<false> { sb: msg };
    w.short(0x8000);
    w.short(n as u16);
    (*d).currentcommit = null_mut();
    true
}
