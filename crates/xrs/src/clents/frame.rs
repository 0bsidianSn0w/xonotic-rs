// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/com_ents.c, cl_ents.c and sv_ents.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! DP1 to DP3: a frame is every visible entity, as changes against the last frame that the client acknowledged.
//! Both sides keep the frames since then in a ring of states.

use super::lerp::move_states;
use super::read::read_update;
use super::write::{write_update, Writer};
use super::*;
use crate::msg::read::short;
use core::ptr::{addr_of, addr_of_mut, copy_nonoverlapping, write_bytes};

const MAX_ENTITY_HISTORY: usize = 64;
const MAX_ENTITY_DATABASE: usize = 65536;

/// EntityFrame_AckFrame: forgets the frames older than `frame`
///
/// # Safety
/// `d` is a database.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe_ack(d: *mut entityframe_database_t, frame: c_int) {
    (*d).ackframenum = frame;
    let num = (*d).numframes as usize;
    let frames = &mut (*d).frames;
    let old = frames[..num].iter().take_while(|f| f.framenum < frame).count();
    frames.copy_within(old..num, 0);
    (*d).numframes -= old as c_int;
}

/// Where a frame's states start in the ring, and how many of them come before its end. Positions only grow, for as
/// long as the database never gets empty; where they pass 2^31 the C's signed % would leave the ring.
fn split(first: c_int, count: usize) -> (usize, usize) {
    let start = first as c_uint as usize % MAX_ENTITY_DATABASE;
    (start, count.min(MAX_ENTITY_DATABASE - start))
}

/// EntityFrame_FetchFrame: copies a frame out of the database, or leaves an empty one numbered -1
///
/// # Safety
/// `d` is a database; `f` is a frame, which may be the deltaframe or framedata of it.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe_fetch(d: *mut entityframe_database_t, framenum: c_int, f: *mut entity_frame_t) {
    (*f).time = 0.0;
    (*f).framenum = -1;
    (*f).numentities = 0;
    (*f).eye = [0.0; 3];
    let num = (*d).numframes as usize;
    let frames = &(*d).frames;
    // the first that isn't older
    let Some(info) = frames[..num].iter().find(|i| i.framenum >= framenum) else { return };
    if info.framenum != framenum {
        return;
    }
    let count = info.endentity.wrapping_sub(info.firstentity) as usize;
    let (start, n) = split(info.firstentity, count);
    let from = addr_of!((*d).entitydata) as *const entity_state_t;
    let to = addr_of_mut!((*f).entitydata) as *mut entity_state_t;
    copy_nonoverlapping(from.add(start), to, n);
    copy_nonoverlapping(from, to.add(n), count - n);
    (*f).framenum = framenum;
    (*f).numentities = count as c_int;
    (*f).eye = (*d).eye;
}

/// EntityFrame_AddFrame_* without the copying: the position of the new frame's `count` states, or None if its number
/// is not above all others.
unsafe fn add_frame(d: *mut entityframe_database_t, eye: [f32; 3], framenum: c_int, count: usize) -> Option<c_int> {
    (*d).eye = eye;
    let mut num = (*d).numframes as usize;
    if num > 0 {
        let used = (*d).frames[num - 1].endentity.wrapping_sub((*d).frames[0].firstentity) as usize;
        if used + count > MAX_ENTITY_DATABASE || num >= MAX_ENTITY_HISTORY {
            // No room: start over. This clears all of the database, also the deltaframe and framedata and the frame
            // numbers, so that the current frame turns out empty; the next ones recover from that.
            write_bytes(d, 0, 1);
            num = 0;
        }
    }
    let frames = &mut (*d).frames;
    frames[num].framenum = framenum;
    let mut last = -1000;
    for f in &frames[..=num] {
        if last >= f.framenum {
            if last == framenum {
                xrs_ents_printf(c"EntityFrame_AddFrame: tried to add out of sequence frame to database\n".as_ptr());
            } else {
                xrs_ents_printf(c"EntityFrame_AddFrame: out of sequence frames in database\n".as_ptr());
            }
            return None;
        }
        last = f.framenum;
    }
    let first = if num > 0 { frames[num - 1].endentity } else { 0 };
    frames[num].firstentity = first;
    frames[num].endentity = first.wrapping_add(count as c_int);
    (*d).numframes += 1;
    Some(first)
}

/// EntityFrame_CL_ReadFrame after the header, which is in d.framedata (number, eye); `deltanum` is the frame this one
/// is against (an unknown one counts as empty).
///
/// # Safety
/// `cl` is the client's state, with a database; `msg` is a valid message (see `take`).
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe_read(cl: *mut client_state_t, msg: *mut sizebuf_t, protocol: Protocol, developer: c_int, deltanum: c_int) {
    let msg = &mut *msg;
    let d = (*cl).entitydatabase;
    let f = addr_of_mut!((*d).framedata);
    let time = (*cl).mtime[0];
    let new = addr_of_mut!((*f).entitydata) as *mut entity_state_t;
    xrs_entframe_ack(d, deltanum);
    let delta = addr_of_mut!((*d).deltaframe);
    xrs_entframe_fetch(d, deltanum, delta);
    let mut old = addr_of!((*delta).entitydata) as *const entity_state_t;
    let oldend = old.add((*delta).numentities as usize);

    // appends a state to the new frame
    let append = |s: &entity_state_t| {
        let n = (*f).numentities as usize;
        if n >= MAX_ENTITY_DATABASE {
            xrs_ents_error(c"EntityFrame_Read: entity list too big".as_ptr());
        }
        let e = new.add(n);
        *e = *s;
        (*e).time = time;
        (*f).numentities += 1;
        e
    };
    loop {
        let word = short(msg) as u16;
        if word == 0xffff || msg.badread {
            break;
        }
        let number = word & 0x7fff;
        // what lies between didn't change
        while old < oldend && (*old).number < number {
            append(&*old);
            old = old.add(1);
        }
        let same = old < oldend && (*old).number == number;
        if word & 0x8000 != 0 {
            if same {
                old = old.add(1);
            } else {
                xrs_ents_printf(c"EntityFrame_Read: REMOVE on unused entity %i\n".as_ptr(), number as c_int);
            }
            continue;
        }
        let e = if same {
            old = old.add(1);
            append(&*old.sub(1))
        } else {
            append(&DEFAULT)
        };
        ensure_entity(cl, number as c_int);
        *(*cl).entities_active.add(number as usize) = 1;
        (*e).active = ACTIVE_NETWORK;
        (*e).number = number;
        read_update(&mut *e, msg, protocol, developer);
    }
    while old < oldend {
        append(&*old);
        old = old.add(1);
    }

    let count = (*f).numentities as usize;
    if let Some(first) = add_frame(d, (*f).eye, (*f).framenum, count) {
        // (the frame is empty here if there was no room, but its place has the size it had)
        let (start, n) = split(first, count);
        let ring = addr_of_mut!((*d).entitydata) as *mut entity_state_t;
        copy_nonoverlapping(new, ring.add(start), n);
        copy_nonoverlapping(new.add(n), ring, count - n);
    }

    // Only the entities of this frame stay active. (The C also means to mark the others' states as inactive, but
    // looks at the flags after clearing them.)
    let num_entities = (*cl).num_entities;
    write_bytes((*cl).entities_active, 0, num_entities as usize);
    let mut number = 1;
    for i in 0..(*f).numentities as usize {
        let s = &*new.add(i);
        number = number.max((s.number as c_int).min(num_entities));
        if number >= num_entities {
            break;
        }
        let ent = (*cl).entities.offset(number as isize);
        (*ent).state_previous = (*ent).state_current;
        (*ent).state_current = *s;
        move_states(cl, ent);
        *(*cl).entities_active.offset(number as isize) = 1;
        number += 1;
    }
}

/// EntityFrame_WriteFrame
///
/// # Safety
/// `msg` is a valid buffer (see `get_space`), `d` a database, `states` has `numstates` pointers to states whose
/// numbers are edicts of the server's program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe_write(
    msg: *mut sizebuf_t,
    d: *mut entityframe_database_t,
    numstates: c_int,
    states: *const *const entity_state_t,
    viewentnum: c_int,
    prog: *const prvm_prog_t,
    protocol: Protocol,
    developer: c_int,
) {
    let states = state_list(states, numstates);
    let msg = &mut *msg;
    (*d).latestframenum = (*d).latestframenum.wrapping_add(1);
    let eye = states.iter().find(|s| s.number as c_int == viewentnum).map_or([0.0; 3], |s| [s.origin[0], s.origin[1], s.origin[2] + 22.0]);
    if let Some(first) = add_frame(d, eye, (*d).latestframenum, states.len()) {
        // (the C copies the array of pointers and what follows it, instead of the states)
        let start = first as c_uint as usize;
        let ring = addr_of_mut!((*d).entitydata) as *mut entity_state_t;
        for (i, s) in states.iter().enumerate().take(MAX_ENTITY_DATABASE) {
            *ring.add((start + i) % MAX_ENTITY_DATABASE) = **s;
        }
    }
    let o = addr_of_mut!((*d).deltaframe);
    xrs_entframe_fetch(d, (*d).ackframenum, o);
    let old = core::slice::from_raw_parts(addr_of!((*o).entitydata) as *const entity_state_t, (*o).numentities as usize);

    let mut w = Writer::<false> { sb: msg };
    w.byte(SVC_ENTITIES);
    w.long((*o).framenum);
    w.long((*d).latestframenum);
    eye.into_iter().for_each(|x| w.float(x));
    let mut onum = 0;
    for ent in states {
        let number = ent.number;
        if has_sendentity(prog, number as c_int) {
            continue;
        }
        while onum < old.len() && old[onum].number < number {
            Writer::<false> { sb: msg }.short(old[onum].number | 0x8000);
            onum += 1;
        }
        let delta = if onum < old.len() && old[onum].number == number {
            onum += 1;
            &old[onum - 1]
        } else {
            &DEFAULT
        };
        write_update(ent, msg, delta, protocol, developer);
    }
    let mut w = Writer::<false> { sb: msg };
    old[onum..].iter().for_each(|o| w.short(o.number | 0x8000));
    w.short(0xffff);
}
