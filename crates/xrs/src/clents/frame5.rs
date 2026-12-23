// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_ents5.c and sv_ents5.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! DP5 and later, what Xonotic speaks. The server tracks which fields of each entity a client hasn't been sent, and
//! fills each packet with the most urgent of them. It logs what went into a packet until the client acknowledges
//! it; what was in a lost one, and hasn't been sent again since, becomes unsent. The client just applies updates.

use super::frame4::print_activity;
use super::lerp::move_states;
use super::read::*;
use super::write::{append, delta_bits5, scratch, write_update5, Server, Writer};
use super::*;
use crate::msg::read::short;
use crate::msg::PROTOCOL_DARKPLACES1;

const PACKETLOGS: usize = 64;
const MAXSTATES: usize = 1024;
const PRIORITYLEVELS: usize = 32;
const MAX_CL_STATS: usize = 256;

/// `entityframe5_changestate_t`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ChangeState {
    pub number: c_uint,
    pub bits: c_uint,
}

/// `entityframe5_packetlog_t`: what was in a packet; packetnumber 0 is unused
#[repr(C)]
pub struct PacketLog {
    pub packetnumber: c_int,
    pub numstates: c_int,
    pub states: [ChangeState; MAXSTATES],
    pub statsdeltabits: [u8; MAX_CL_STATS / 8],
}

/// `entityframe5_database_t`
#[repr(C)]
pub struct Database5 {
    pub latestframenum: c_int,
    pub viewentnum: c_int,
    pub packetlog: [PacketLog; PACKETLOGS],
    /// how long the arrays are
    pub maxedicts: c_int,
    /// the unsent fields of each entity
    pub deltabits: *mut c_int,
    /// how urgent they are; 0 for nothing to send
    pub priorities: *mut u8,
    /// the last frame each was sent in
    pub updateframenum: *mut c_int,
    pub states: *mut entity_state_t,
    /// one bit each: active
    pub visiblebits: *mut u8,
    pub prioritychaincounts: [c_int; PRIORITYLEVELS],
    pub prioritychains: [[u16; MAXSTATES]; PRIORITYLEVELS],
}
const _: () = assert!(core::mem::offset_of!(Database5, prioritychains) == 527032 && core::mem::offset_of!(Database5, maxedicts) == 526856);

/// `xrs_entsend5_t`: one frame to one client
#[repr(C)]
pub struct Send {
    pub prog: *const prvm_prog_t,
    pub models: *const *mut model_t,
    /// the client's stats, and which of them it hasn't been sent (one bit each)
    pub stats: *const c_int,
    pub statsdeltabits: *mut u8,
    /// MAX_EDICTS ints that are free to use
    pub scratch: *mut c_int,
    pub time: f64,
    pub protocol: Protocol,
    pub maxclients: c_int,
    pub developer: c_int,
    pub maxsize: c_int,
    pub viewentnum: c_int,
    pub movesequence: c_uint,
    pub need_empty: bool,
}
const _: () = assert!(core::mem::size_of::<Send>() == 80);

/// EntityFrame5_CL_ReadFrame after the header
///
/// # Safety
/// `cl` is the client's state; `msg` is a valid message (see `take`).
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe5_read(cl: *mut client_state_t, msg: *mut sizebuf_t, developer: c_int) {
    let msg = &mut *msg;
    loop {
        // up to the removal of the world, which is the end
        let n = short(msg) as u16;
        if n == 0x8000 || msg.badread {
            break;
        }
        let number = n & 0x7fff;
        ensure_entity(cl, number as c_int);
        let ent = (*cl).entities.add(number as usize);
        (*ent).state_previous = (*ent).state_current;
        let s = &mut (*ent).state_current;
        if n & 0x8000 != 0 {
            *s = DEFAULT;
        } else {
            read_update5(s, number as c_int, msg, (*cl).time, developer);
        }
        let active = s.active == ACTIVE_NETWORK;
        *(*cl).entities_active.add(number as usize) = active as u8;
        s.time = (*cl).mtime[0];
        s.number = number;
        if active {
            move_states(cl, ent);
        }
        if developer >= 2 {
            print_activity(ent, number as c_int);
        }
    }
}

/// EntityState5_Priority: how urgent the unsent fields of an entity are, one more than in the last frame at least
///
/// # Safety
/// `d` is a database with an entity `num`.
unsafe fn priority(d: *mut Database5, num: c_int, maxclients: c_int) -> u8 {
    const MAX: c_int = PRIORITYLEVELS as c_int - 1;
    // the player's own entity goes first
    if num == (*d).viewentnum {
        return MAX as u8;
    }
    let state = |n: c_int| &*(*d).states.offset(n as isize);
    let mut priority = *(*d).priorities.offset(num as isize) as c_int + 1;
    if num <= maxclients {
        priority += 1;
    }
    // removals are only 2 bytes
    if state(num).active != ACTIVE_NETWORK {
        return (priority + 1).min(MAX) as u8;
    }
    if *(*d).deltabits.offset(num as isize) & (E5_FULLUPDATE | E5_ATTACHMENT | E5_MODEL | E5_FLAGS | E5_COLORMAP) != 0 {
        priority += 1;
    }
    // attached entities are where the one they are attached to is
    let (mut at, mut next) = (num, num);
    let mut limit = 0;
    while limit < 256 {
        at = next;
        let s = state(at);
        if s.flags as c_int & RENDER_VIEWMODEL != 0 {
            next = (*d).viewentnum;
        } else if s.tagentity != 0 {
            next = s.tagentity as c_int;
        } else {
            break;
        }
        // (the C reads one past the end if this is the first number beyond it)
        if (*d).maxedicts <= next {
            xrs_ents_expand5(d, (next + 256) & !255);
        }
        limit += 1;
    }
    if limit == 256 {
        xrs_ents_dprintf(c"Protocol: Runaway loop recursing tagentity links on entity %i\n".as_ptr(), next);
    }
    let netcenter = state(at).netcenter;
    let view = state((*d).viewentnum).netcenter;
    let delta = [view[0] - netcenter[0], view[1] - netcenter[1], view[2] - netcenter[2]];
    // closer than 1024 (the C takes the root of this float in double, which makes no difference)
    if delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2] < 1024.0 * 1024.0 {
        priority += 1;
    }
    priority.min(MAX) as u8
}

/// takes a removed entity out of the database
#[inline(always)]
unsafe fn remove(d: *mut Database5, num: usize) {
    *(*d).deltabits.add(num) = E5_FULLUPDATE;
    raise(d, num, 8); // removals are cheap
    *(*d).states.add(num) = DEFAULT;
    (*(*d).states.add(num)).number = num as u16;
}

#[inline(always)]
unsafe fn raise(d: *mut Database5, num: usize, priority: u8) {
    let p = (*d).priorities.add(num);
    *p = (*p).max(priority);
}

/// removes all entities from `num` up to `end` that are still active
#[inline(always)]
unsafe fn remove_gap(d: *mut Database5, mut num: usize, end: usize) {
    while num < end {
        let bits = (*d).visiblebits.add(num >> 3);
        // eight at a time while there is nothing
        if *bits == 0 {
            num = (num | 7) + 1;
            continue;
        }
        if *bits & 1 << (num & 7) != 0 {
            *bits &= !(1 << (num & 7));
            remove(d, num);
        }
        num += 1;
    }
}

/// EntityFrame5_WriteFrame: the client's changed stats and the changes to `states`, most urgent first, as far as
/// there is room. False if there was nothing to send and it doesn't need an empty frame.
///
/// # Safety
/// `send` is filled in from the server and one client; `msg` is a valid buffer (see `get_space`), `d` the client's
/// database, `states` has `numstates` pointers to states sorted by number, all below prog.max_edicts.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe5_write(send: *const Send, msg: *mut sizebuf_t, d: *mut Database5, numstates: c_int, states: *const *const entity_state_t) -> bool {
    let send = &*send;
    let msg = &mut *msg;
    let states = state_list(states, numstates);
    let sv = Server { prog: send.prog, models: send.models, time: send.time, maxclients: send.maxclients, developer: send.developer };
    if (*send.prog).max_edicts > (*d).maxedicts {
        xrs_ents_expand5(d, (*send.prog).max_edicts);
    }
    let framenum = (*d).latestframenum.wrapping_add(1);
    (*d).viewentnum = send.viewentnum;

    // a full log means that the client hasn't answered for long: count it all as lost
    let slot = (*d).packetlog.iter().position(|p| p.packetnumber == 0).unwrap_or_else(|| {
        xrs_ents_dprintf(c"EntityFrame5_WriteFrame: packetlog overflow for a client, resetting\n".as_ptr());
        xrs_entframe5_lost(d, framenum, send.statsdeltabits, send.scratch);
        0
    });
    let log = core::ptr::addr_of_mut!((*d).packetlog[slot]);

    // what changed since the last frame
    let mut num = 1;
    for &n in states {
        // those between that aren't sent any more
        if num < n.number as usize {
            remove_gap(d, num, n.number as usize);
            num = n.number as usize;
        }
        let bits = (*d).visiblebits.add(num >> 3);
        if *bits & 1 << (num & 7) == 0 {
            // new: urgent enough that projectiles go with the first frame, but not because of its age
            *(*d).updateframenum.add(num) = framenum;
            raise(d, num, 4);
            *bits |= 1 << (num & 7);
        }
        let s = (*d).states.add(num);
        *(*d).deltabits.add(num) |= delta_bits5(&*s, n);
        raise(d, num, 1);
        *s = *n;
        (*s).number = num as u16;
        num += 1;
    }
    remove_gap(d, num, (*d).maxedicts as usize);

    // sort what there is to send by priority
    (*d).prioritychaincounts = [0; PRIORITYLEVELS];
    let mut something = false;
    let mut num = 0;
    // (finding the root of an attachment can move and extend the arrays)
    while num < (*d).maxedicts as usize {
        if num + 8 <= (*d).maxedicts as usize && ((*d).priorities.add(num) as *const u64).read_unaligned() == 0 {
            num += 8;
            continue;
        }
        let old = *(*d).priorities.add(num);
        if old != 0 {
            if *(*d).deltabits.add(num) != 0 {
                if (old as usize) < PRIORITYLEVELS - 1 {
                    let new = priority(d, num as c_int, send.maxclients);
                    *(*d).priorities.add(num) = new;
                }
                something |= num != 0;
                let p = *(*d).priorities.add(num) as usize;
                let count = &mut (*d).prioritychaincounts[p];
                if (*count as usize) < MAXSTATES {
                    (*d).prioritychains[p][*count as usize] = num as u16;
                    *count += 1;
                }
            } else {
                *(*d).priorities.add(num) = 0;
            }
        }
        num += 1;
    }

    let mut logged = false;
    let mut start_log = move || {
        if !logged {
            logged = true;
            (*log).packetnumber = framenum;
            (*log).numstates = 0;
            (*log).statsdeltabits = [0; MAX_CL_STATS / 8];
        }
    };
    // changed stats, in the protocols that have them here
    if !matches!(send.protocol, PROTOCOL_DARKPLACES5..=PROTOCOL_DARKPLACES1 | 9..=11 | PROTOCOL_NEHAHRABJP..=15) {
        let mut i = 0;
        while i < MAX_CL_STATS {
            let unsent = send.statsdeltabits.add(i >> 3);
            if *unsent == 0 {
                i = (i | 7) + 1;
                continue;
            }
            if *unsent & 1 << (i & 7) != 0 {
                if msg.cursize + 6 + 11 > send.maxsize {
                    break;
                }
                *unsent &= !(1 << (i & 7));
                start_log();
                (*log).statsdeltabits[i >> 3] |= 1 << (i & 7);
                let value = *send.stats.add(i);
                let mut w = Writer::<false> { sb: msg };
                if (0..256).contains(&value) {
                    w.byte(SVC_UPDATESTATUBYTE);
                    w.byte(i as u8);
                    w.byte(value as u8);
                } else {
                    w.byte(SVC_UPDATESTAT);
                    w.byte(i as u8);
                    w.long(value);
                }
                something = true;
            }
            i += 1;
        }
    }
    if !something && !send.need_empty {
        return false;
    }
    start_log();

    if send.developer >= 10 {
        xrs_ents_printf(c"send: svc_entities %i\n".as_ptr(), framenum);
    }
    (*d).latestframenum = framenum;
    let mut w = Writer::<false> { sb: msg };
    w.byte(SVC_ENTITIES);
    w.long(framenum);
    if has_movesequence(send.protocol) {
        w.long(send.movesequence as c_int);
    }
    let mut data = [0u8; 128];
    let mut buf = scratch(&mut data);
    'full: for p in (0..PRIORITYLEVELS).rev() {
        for i in 0..(*d).prioritychaincounts[p] as usize {
            if (*log).numstates as usize >= MAXSTATES {
                break 'full;
            }
            let num = (*d).prioritychains[p][i] as usize;
            let s = &*(*d).states.add(num);
            let bits = (*d).deltabits.add(num);
            if *bits & E5_FULLUPDATE != 0 {
                *bits = E5_FULLUPDATE | delta_bits5(&DEFAULT, s);
            }
            buf.cursize = 0;
            write_update5(&sv, num as c_int, s, *bits, &mut buf);
            // no room for this one: maybe for the next, with the terminator
            if msg.cursize + buf.cursize + 2 > send.maxsize {
                continue;
            }
            append(msg, core::slice::from_raw_parts(buf.data, buf.cursize as usize));
            *(*d).updateframenum.add(num) = framenum;
            (*log).states[(*log).numstates as usize] = ChangeState { number: num as c_uint, bits: *bits as c_uint };
            (*log).numstates += 1;
            *bits = 0;
            *(*d).priorities.add(num) = 0;
        }
    }
    Writer::<false> { sb: msg }.short(0x8000);
    true
}

/// whether svc_entities has the number of the last movement after its own
fn has_movesequence(protocol: Protocol) -> bool {
    !matches!(protocol, PROTOCOL_DARKPLACES6..=PROTOCOL_DARKPLACES1 | 9..=11)
}

/// EntityFrame5_LostFrame: packets up to `framenum` got lost; what they had becomes unsent again, unless a later
/// one had it, too. Also for the client's stats.
///
/// # Safety
/// `d` is a database, `statsdeltabits` has a bit for each stat, `scratch` MAX_EDICTS ints that are free to use.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe5_lost(d: *mut Database5, framenum: c_int, statsdeltabits: *mut u8, scratch: *mut c_int) {
    // (the C has MAX_EDICTS here and reads on if the database has more)
    let count = (*d).maxedicts.clamp(0, MAX_EDICTS) as usize;
    let lost = core::slice::from_raw_parts_mut(scratch, count);
    lost.fill(0);
    let mut lost_stats = [0u8; MAX_CL_STATS / 8];
    let mut any = false;
    // In the order of the log, which is not always that of the packets: the C calls qsort for that, but with the
    // count and the size swapped, which sorts pointers that are already in order.
    for p in (*d).packetlog.iter_mut().filter(|p| p.packetnumber != 0) {
        let states = &p.states[..p.numstates as usize];
        if p.packetnumber <= framenum {
            any = true;
            for s in states {
                if let Some(l) = lost.get_mut(s.number as usize) {
                    *l |= s.bits as c_int;
                }
            }
            lost_stats.iter_mut().zip(&p.statsdeltabits).for_each(|(l, s)| *l |= s);
            p.packetnumber = 0;
        } else if any {
            for s in states {
                if let Some(l) = lost.get_mut(s.number as usize) {
                    *l &= !s.bits as c_int;
                }
            }
            lost_stats.iter_mut().zip(&p.statsdeltabits).for_each(|(l, s)| *l &= !s);
        }
    }
    if !any {
        return;
    }
    for (i, &l) in lost.iter().enumerate() {
        if l == 0 {
            continue;
        }
        let unsent = (*d).deltabits.add(i);
        let bits = l & !*unsent;
        if bits != 0 {
            *unsent |= bits;
            raise(d, i, if bits & (E5_FULLUPDATE | E5_ATTACHMENT | E5_MODEL | E5_COLORMAP) != 0 { 4 } else { 1 });
        }
    }
    for (l, bits) in lost_stats.iter().enumerate() {
        *statsdeltabits.add(l) |= bits;
    }
}

/// EntityFrame5_AckFrame: the client has all up to `framenum`, or knows that it hasn't
///
/// # Safety
/// `d` is a database.
#[no_mangle]
pub unsafe extern "C" fn xrs_entframe5_ack(d: *mut Database5, framenum: c_int) {
    for p in &mut (*d).packetlog {
        if p.packetnumber <= framenum {
            p.packetnumber = 0;
        }
    }
}
