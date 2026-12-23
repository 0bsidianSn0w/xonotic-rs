// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_ents_qw.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! QuakeWorld: players have a message of their own, other entities come in frames ("packet entities") that are
//! changes against one that the client asked for. The client keeps the frames of the last 64 packets.

use super::angles::calc_roll;
use super::lerp::move_states;
use super::*;
use crate::msg::buffer::take;
use crate::msg::read::{short, xrs_msg_read_vector};

/// `xrs_entqw_t`
#[repr(C)]
pub struct QwSetup {
    pub cl: *mut client_state_t,
    pub msg: *mut sizebuf_t,
    pub protocol: Protocol,
    pub developer: c_int,
    /// cl_rollangle, cl_rollspeed
    pub rollangle: f32,
    pub rollspeed: f32,
    pub incoming_sequence: c_uint,
    pub outgoing_sequence: c_uint,
}
const _: () = assert!(core::mem::size_of::<QwSetup>() == 40);

const UPDATE_BACKUP: c_uint = 64;
const MAX_PACKET_ENTITIES: c_int = 64;

const INTEF_FLAG1QW: u8 = 1;
const INTEF_FLAG2QW: u8 = 2;

// what a player's update has
const PF_MSEC: c_int = 1 << 0;
const PF_COMMAND: c_int = 1 << 1;
const PF_VELOCITY1: c_int = 1 << 2;
const PF_MODEL: c_int = 1 << 5;
const PF_SKINNUM: c_int = 1 << 6;
const PF_EFFECTS: c_int = 1 << 7;
const PF_WEAPONFRAME: c_int = 1 << 8;
const PF_DEAD: c_int = 1 << 9;
const PF_GIB: c_int = 1 << 10;

// what a player's command has
const CM_ANGLE1: c_int = 1 << 0;
const CM_ANGLE3: c_int = 1 << 1;
const CM_FORWARD: c_int = 1 << 2;
const CM_BUTTONS: c_int = 1 << 5;
const CM_IMPULSE: c_int = 1 << 6;
const CM_ANGLE2: c_int = 1 << 7;

// what an entity's update has: the high bits are in the first 16 bits, along with the number
const U_ORIGIN1: c_int = 1 << 9;
const U_ORIGIN2: c_int = 1 << 10;
const U_ORIGIN3: c_int = 1 << 11;
const U_ANGLE2: c_int = 1 << 12;
const U_FRAME: c_int = 1 << 13;
const U_REMOVE: c_int = 1 << 14;
const U_MOREBITS: c_int = 1 << 15;
const U_ANGLE1: c_int = 1 << 0;
const U_ANGLE3: c_int = 1 << 1;
const U_MODEL: c_int = 1 << 2;
const U_COLORMAP: c_int = 1 << 3;
const U_SKIN: c_int = 1 << 4;
const U_EFFECTS: c_int = 1 << 5;
const U_SOLID: c_int = 1 << 6;

const STAT_WEAPONFRAME: usize = 5;
const STAT_VIEWHEIGHT: usize = 16;

#[inline(always)]
unsafe fn byte(msg: &mut sizebuf_t) -> c_int {
    take::<1>(msg).map_or(-1, |b| b[0] as c_int)
}

/// QW_TranslateEffects: the first four and the last two bits are the same, FLAG1 and FLAG2 are not
fn translate_effects(s: &mut entity_state_t, qw: c_int, maxclients: c_int) {
    s.effects = qw & (EF_BRIGHTFIELD | EF_MUZZLEFLASH);
    s.internaleffects = 0;
    // a carried CTF flag on players; on others as FTEQW does
    let player = s.number as c_int <= maxclients;
    for (bit, effect, internal) in [(16, EF_NODRAW, INTEF_FLAG1QW), (32, EF_ADDITIVE, INTEF_FLAG2QW)] {
        if qw & bit != 0 {
            if player {
                s.internaleffects |= internal;
            } else {
                s.effects |= effect;
            }
        }
    }
    // only the first of these
    let colors = qw & (EF_RED | EF_BLUE);
    s.effects |= if colors != 0 {
        colors
    } else if qw & EF_BRIGHTLIGHT != 0 {
        EF_BRIGHTLIGHT
    } else {
        qw & EF_DIMLIGHT
    };
}

/// EntityStateQW_ReadPlayerUpdate
///
/// # Safety
/// `q` is filled in from the client; its message is valid (see `take`).
#[no_mangle]
pub unsafe extern "C" fn xrs_entqw_player(q: *const QwSetup) {
    let q = &*q;
    let cl = q.cl;
    let msg = &mut *q.msg;
    let number = byte(msg) + 1;
    // (the C writes past the entities for slot 255)
    if number >= (*cl).max_entities {
        xrs_ents_expand(number);
    }
    let ent = (*cl).entities.offset(number as isize);
    (*ent).state_previous = (*ent).state_current;
    let s = &mut (*ent).state_current;
    *s = DEFAULT;
    s.active = ACTIVE_NETWORK;
    s.number = number as u16;
    s.colormap = number as u8;
    let flags = short(msg) as c_int;
    xrs_msg_read_vector(msg, s.origin.as_mut_ptr(), q.protocol);
    s.frame = byte(msg) as u16;
    // how old the player's last input was when the server got ours
    let msec = if flags & PF_MSEC != 0 { byte(msg) } else { 0 };
    let mut viewangles = [0.0f32; 3];
    if flags & PF_COMMAND != 0 {
        let bits = byte(msg);
        for (i, bit) in [CM_ANGLE1, CM_ANGLE2, CM_ANGLE3].into_iter().enumerate() {
            if bits & bit != 0 {
                viewangles[i] = short(msg) as f32 * (360.0 / 65536.0);
            }
        }
        // the movement, buttons, impulse and time aren't used
        for i in 0..3 {
            if bits & CM_FORWARD << i != 0 {
                short(msg);
            }
        }
        for bit in [CM_BUTTONS, CM_IMPULSE] {
            if bits & bit != 0 {
                byte(msg);
            }
        }
        byte(msg);
    }
    let mut velocity = [0.0f32; 3];
    for (i, v) in velocity.iter_mut().enumerate() {
        if flags & PF_VELOCITY1 << i != 0 {
            *v = short(msg) as f32;
        }
    }
    s.modelindex = if flags & PF_MODEL != 0 { byte(msg) } else { (*cl).qw_modelindex_player } as u16;
    if flags & PF_SKINNUM != 0 {
        s.skin = byte(msg) as u8;
    }
    if flags & PF_EFFECTS != 0 {
        translate_effects(s, byte(msg), (*cl).maxclients);
    }
    let weaponframe = if flags & PF_WEAPONFRAME != 0 { byte(msg) } else { 0 };

    let own = number == (*cl).playerentity;
    if own {
        viewangles = (*cl).viewangles;
    }
    // models only tilt a little when the player looks up or down, and lean into sideways movement
    s.angles = [(viewangles[0] as f64 * -0.0333) as f32, viewangles[1], 0.0];
    s.angles[2] = calc_roll(&s.angles, &velocity, q.rollangle, q.rollspeed) * 4.0;
    if own {
        let c = &mut *cl;
        c.mpunchangle = [[0.0; 3], c.mpunchangle[0]];
        c.mpunchvector = [[0.0; 3], c.mpunchvector[0]];
        c.mvelocity = [velocity, c.mvelocity[0]];
        c.mviewzoom = [1.0, c.mviewzoom[0]];
        c.idealpitch = 0.0;
        c.stats[STAT_WEAPONFRAME] = weaponframe;
        c.stats[STAT_VIEWHEIGHT] = if flags & PF_GIB != 0 {
            8
        } else if flags & PF_DEAD != 0 {
            -16
        } else {
            22
        };
    }
    *(*cl).entities_active.offset(number as isize) = 1;
    // the protocol has no clock
    (*ent).state_current.time = (*cl).mtime[0] - msec as f64 * 0.001;
    move_states(cl, ent);
}

/// EntityStateQW_ReadEntityUpdate: `word` has the number and the first bits
unsafe fn read_update(s: &mut entity_state_t, word: c_int, msg: &mut sizebuf_t, maxclients: c_int, developer: c_int) {
    s.active = ACTIVE_NETWORK;
    s.number = word as u16 & 511;
    let mut bits = word & !511;
    if bits & U_MOREBITS != 0 {
        bits |= byte(msg);
    }
    let has = |b: c_int| bits & b != 0;
    if has(U_MODEL) {
        s.modelindex = byte(msg) as u16;
    }
    if has(U_FRAME) {
        s.frame = byte(msg) as u16;
    }
    if has(U_COLORMAP) {
        s.colormap = byte(msg) as u8;
    }
    if has(U_SKIN) {
        s.skin = byte(msg) as u8;
    }
    let mut effects = 0;
    if has(U_EFFECTS) {
        effects = byte(msg);
        translate_effects(s, effects, maxclients);
    }
    for (i, (origin, angle)) in [(U_ORIGIN1, U_ANGLE1), (U_ORIGIN2, U_ANGLE2), (U_ORIGIN3, U_ANGLE3)].into_iter().enumerate() {
        if has(origin) {
            s.origin[i] = short(msg) as f32 * 0.125;
        }
        if has(angle) {
            s.angles[i] = byte(msg) as i8 as f32 * (360.0 / 256.0);
        }
    }
    if developer >= 2 {
        xrs_ents_printf(c"ReadFields e%i".as_ptr(), s.number as c_int);
        for (bit, f, v) in [
            (U_MODEL, c" U_MODEL %i", s.modelindex as c_int),
            (U_FRAME, c" U_FRAME %i", s.frame as c_int),
            (U_COLORMAP, c" U_COLORMAP %i", s.colormap as c_int),
            (U_SKIN, c" U_SKIN %i", s.skin as c_int),
            (U_EFFECTS, c" U_EFFECTS %i", effects),
        ] {
            if has(bit) {
                xrs_ents_printf(f.as_ptr(), v);
            }
        }
        for (bit, f, v) in [
            (U_ORIGIN1, c" U_ORIGIN1 %f", s.origin[0]),
            (U_ANGLE1, c" U_ANGLE1 %f", s.angles[0]),
            (U_ORIGIN2, c" U_ORIGIN2 %f", s.origin[1]),
            (U_ANGLE2, c" U_ANGLE2 %f", s.angles[1]),
            (U_ORIGIN3, c" U_ORIGIN3 %f", s.origin[2]),
            (U_ANGLE3, c" U_ANGLE3 %f", s.angles[2]),
        ] {
            if has(bit) {
                xrs_ents_printf(f.as_ptr(), v as f64);
            }
        }
        if has(U_SOLID) {
            xrs_ents_printf(c" U_SOLID".as_ptr());
        }
        xrs_ents_printf(c"\n".as_ptr());
    }
}

/// EntityFrameQW_CL_ReadFrame: one frame of the entities that aren't players
///
/// # Safety
/// `q` is filled in from the client, which has a database; its message is valid (see `take`).
#[no_mangle]
pub unsafe extern "C" fn xrs_entqw_read(q: *const QwSetup, mut delta: bool) {
    let q = &*q;
    let (cl, msg, developer) = (q.cl, &mut *q.msg, q.developer);
    let snapshots = core::ptr::addr_of_mut!((*(*cl).entitydatabaseqw).snapshot) as *mut entityframeqw_snapshot_t;
    let mut invalid = false;
    (*cl).qw_validsequence = q.incoming_sequence;
    let index = q.incoming_sequence % UPDATE_BACKUP;
    let new = snapshots.add(index as usize);
    core::ptr::write_bytes(new, 0, 1);
    let mut old = new;
    if delta {
        // the frame that this one is against, which should be the one that was asked for with the last input
        let from = byte(msg) as c_uint;
        let asked = (*cl).qw_deltasequence[index as usize];
        if from % UPDATE_BACKUP != asked % UPDATE_BACKUP {
            xrs_ents_dprintf(c"WARNING: from mismatch\n".as_ptr());
        }
        if asked != c_uint::MAX {
            if q.outgoing_sequence.wrapping_sub(asked) >= UPDATE_BACKUP - 1 {
                xrs_ents_dprintf(c"delta update too old\n".as_ptr());
                (*new).invalid = true;
                invalid = true;
                delta = false;
            }
            old = snapshots.add((asked % UPDATE_BACKUP) as usize);
        } else {
            delta = false;
        }
    }
    // tells the server that the client can't use this
    if invalid {
        (*cl).qw_validsequence = 0;
    }

    let entities = |s: *mut entityframeqw_snapshot_t| core::ptr::addr_of_mut!((*s).entities) as *mut entity_state_t;
    let slot = move || {
        let n = (*new).num_entities;
        if n >= MAX_PACKET_ENTITIES {
            xrs_ents_error(c"EntityFrameQW_CL_ReadFrame: newsnap->num_entities == MAX_PACKETENTITIES".as_ptr());
        }
        entities(new).offset(n as isize)
    };
    // the next entity of the old frame, or a number above all others
    let next = |i: c_int| if i >= (*old).num_entities { 9999 } else { (*entities(old).offset(i as isize)).number as c_int };
    let mut oldindex = 0;
    loop {
        let word = short(msg) as u16 as c_int;
        if msg.badread {
            return; // the parser prints an error
        }
        let number = if word == 0 { 512 } else { word & 511 };
        let mut oldnum = if delta { next(oldindex) } else { 9999 };
        // what lies between didn't change
        while number > oldnum {
            if developer >= 2 {
                xrs_ents_printf(c"copy %i\n".as_ptr(), oldnum);
            }
            *slot() = *entities(old).offset(oldindex as isize);
            (*new).num_entities += 1;
            oldindex += 1;
            oldnum = next(oldindex);
        }
        if word == 0 {
            break;
        }
        let same = number == oldnum;
        let remove = word & U_REMOVE != 0;
        if developer >= 2 {
            let f = if remove {
                c"remove %i\n"
            } else if same {
                c"delta %i\n"
            } else {
                c"baseline %i\n"
            };
            xrs_ents_printf(f.as_ptr(), number);
        }
        if remove {
            if !same && !delta && !invalid {
                (*cl).qw_validsequence = 0;
                xrs_ents_printf(c"^3WARNING: U_REMOVE %i on full update\n".as_ptr(), number);
            }
        } else {
            let e = slot();
            *e = if same {
                *entities(old).offset(oldindex as isize)
            } else if number < (*cl).max_entities {
                (*(*cl).entities.offset(number as isize)).state_baseline
            } else {
                DEFAULT // (the C reads past the entities)
            };
            read_update(&mut *e, word, msg, (*cl).maxclients, developer);
            (*new).num_entities += 1;
        }
        if same {
            oldindex += 1;
        }
    }

    // room for all entities seen so far
    let count = (*new).num_entities;
    let last = if count > 0 { (*entities(new).offset(count as isize - 1)).number as c_int } else { 1 };
    ensure_entity(cl, last);

    let num_entities = (*cl).num_entities;
    let mut number = (*cl).maxclients + 1;
    for i in 0..=count {
        let next = if i >= count { num_entities } else { (*entities(new).offset(i as isize)).number as c_int };
        // those that aren't in this frame
        while number < next {
            let active = (*cl).entities_active.offset(number as isize);
            if *active != 0 {
                *active = 0;
                (*(*cl).entities.offset(number as isize)).state_current.active = ACTIVE_NOT;
            }
            number += 1;
        }
        // (always the case after the frame's last)
        if number >= num_entities {
            break;
        }
        let ent = (*cl).entities.offset(number as isize);
        (*ent).state_previous = (*ent).state_current;
        (*ent).state_current = *entities(new).offset(i as isize);
        (*ent).state_current.time = (*cl).mtime[0];
        move_states(cl, ent);
        *(*cl).entities_active.offset(number as isize) = 1;
        number += 1;
    }
}
