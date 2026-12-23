// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_ents_nq.c and sv_ents_nq.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! NetQuake and its extensions: each update is against the entity's baseline, and entities that aren't in a frame
//! are gone.

use super::lerp::move_states;
use super::write::{append, scratch, Writer};
use super::*;
use crate::cltrace::c_int as int_of;
use crate::msg::buffer::take;
use crate::msg::read::{short, xrs_msg_read_angle, xrs_msg_read_coord};
use crate::msg::write::{xrs_msg_write_angle, xrs_msg_write_coord};

const U_MOREBITS: c_uint = 1 << 0;
const U_ORIGIN1: c_uint = 1 << 1;
const U_ORIGIN2: c_uint = 1 << 2;
const U_ORIGIN3: c_uint = 1 << 3;
const U_ANGLE2: c_uint = 1 << 4;
const U_STEP: c_uint = 1 << 5;
const U_FRAME: c_uint = 1 << 6;
const U_SIGNAL: c_uint = 1 << 7;
const U_ANGLE1: c_uint = 1 << 8;
const U_ANGLE3: c_uint = 1 << 9;
const U_MODEL: c_uint = 1 << 10;
const U_COLORMAP: c_uint = 1 << 11;
const U_SKIN: c_uint = 1 << 12;
const U_EFFECTS: c_uint = 1 << 13;
const U_LONGENTITY: c_uint = 1 << 14;
const U_EXTEND1: c_uint = 1 << 15;
const U_DELTA: c_uint = 1 << 16;
const U_ALPHA: c_uint = 1 << 17;
const U_SCALE: c_uint = 1 << 18;
const U_EFFECTS2: c_uint = 1 << 19;
const U_GLOWSIZE: c_uint = 1 << 20;
const U_GLOWCOLOR: c_uint = 1 << 21;
const U_COLORMOD: c_uint = 1 << 22;
const U_EXTEND2: c_uint = 1 << 23;
const U_GLOWTRAIL: c_uint = 1 << 24;
const U_VIEWMODEL: c_uint = 1 << 25;
const U_FRAME2: c_uint = 1 << 26;
const U_MODEL2: c_uint = 1 << 27;
const U_EXTERIORMODEL: c_uint = 1 << 28;

/// model indexes are 16 bits
fn is_bjp(protocol: Protocol) -> bool {
    (PROTOCOL_NEHAHRABJP..=15).contains(&protocol)
}

#[inline(always)]
unsafe fn byte(msg: &mut sizebuf_t) -> c_int {
    take::<1>(msg).map_or(-1, |b| b[0] as c_int)
}

/// EntityFrameQuake_ReadEntity: one update, of which `bits` is the first byte
///
/// # Safety
/// `cl` is the client's state; `msg` is a valid message (see `take`).
#[no_mangle]
pub unsafe extern "C" fn xrs_entquake_read(cl: *mut client_state_t, msg: *mut sizebuf_t, protocol: Protocol, bits: c_int) {
    let msg = &mut *msg;
    let mut bits = bits as c_uint;
    if bits & U_MOREBITS != 0 {
        bits |= (byte(msg) << 8) as c_uint;
    }
    if bits & U_EXTEND1 != 0 && protocol != PROTOCOL_NEHAHRAMOVIE {
        bits |= (byte(msg) << 16) as c_uint;
        if bits & U_EXTEND2 != 0 {
            bits |= (byte(msg) << 24) as c_uint;
        }
    }
    let num = if bits & U_LONGENTITY != 0 { short(msg) as u16 as c_int } else { byte(msg) };
    if num >= MAX_EDICTS {
        xrs_ents_error(c"EntityFrameQuake_ReadEntity: entity number (%i) >= MAX_EDICTS (%i)".as_ptr(), num, MAX_EDICTS);
    }
    if num < 1 {
        xrs_ents_error(c"EntityFrameQuake_ReadEntity: invalid entity number (%i)".as_ptr(), num);
    }
    ensure_entity(cl, num);
    let ent = (*cl).entities.offset(num as isize);
    // a baseline is always active, but an entity that was missing in the last frame isn't
    let mut s = if bits & U_DELTA != 0 { (*ent).state_current } else { entity_state_t { active: ACTIVE_NETWORK, ..(*ent).state_baseline } };
    (*cl).isquakeentity[num as usize] = 1;
    (*cl).lastquakeentity = (*cl).lastquakeentity.max(num);
    s.number = num as u16;
    s.time = (*cl).mtime[0];
    let mut flags = 0;
    if bits & U_MODEL != 0 {
        s.modelindex = if is_bjp(protocol) { short(msg) as u16 } else { s.modelindex & 0xff00 | byte(msg) as u16 };
    }
    if bits & U_FRAME != 0 {
        s.frame = s.frame & 0xff00 | byte(msg) as u16;
    }
    if bits & U_COLORMAP != 0 {
        s.colormap = byte(msg) as u8;
    }
    if bits & U_SKIN != 0 {
        s.skin = byte(msg) as u8;
    }
    if bits & U_EFFECTS != 0 {
        s.effects = s.effects & 0xff00 | byte(msg);
    }
    for (i, (origin, angle)) in [(U_ORIGIN1, U_ANGLE1), (U_ORIGIN2, U_ANGLE2), (U_ORIGIN3, U_ANGLE3)].into_iter().enumerate() {
        if bits & origin != 0 {
            s.origin[i] = xrs_msg_read_coord(msg, protocol);
        }
        if bits & angle != 0 {
            s.angles[i] = xrs_msg_read_angle(msg, protocol);
        }
    }
    if bits & U_STEP != 0 {
        flags |= RENDER_STEP;
    }
    if bits & U_ALPHA != 0 {
        s.alpha = byte(msg) as u8;
    }
    if bits & U_SCALE != 0 {
        s.scale = byte(msg) as u8;
    }
    if bits & U_EFFECTS2 != 0 {
        s.effects = s.effects & 0x00ff | byte(msg) << 8;
    }
    if bits & U_GLOWSIZE != 0 {
        s.glowsize = byte(msg) as u8;
    }
    if bits & U_GLOWCOLOR != 0 {
        s.glowcolor = byte(msg) as u8;
    }
    if bits & U_COLORMOD != 0 {
        // 3 bits red and green, 2 bits blue
        let c = byte(msg);
        s.colormod = [((c >> 5 & 7) as f32 * (32.0 / 7.0)) as u8, ((c >> 2 & 7) as f32 * (32.0 / 7.0)) as u8, ((c & 3) as f32 * (32.0 / 3.0)) as u8];
    }
    if bits & U_GLOWTRAIL != 0 {
        flags |= RENDER_GLOWTRAIL;
    }
    if bits & U_FRAME2 != 0 {
        s.frame = s.frame & 0x00ff | (byte(msg) << 8) as u16;
    }
    if bits & U_MODEL2 != 0 {
        s.modelindex = s.modelindex & 0x00ff | (byte(msg) << 8) as u16;
    }
    if bits & U_VIEWMODEL != 0 {
        flags |= RENDER_VIEWMODEL;
    }
    if bits & U_EXTERIORMODEL != 0 {
        flags |= RENDER_EXTERIORMODEL;
    }
    s.flags = flags as u8;

    // the Nehahra movie has its own extension: version, alpha, and in version 2 fullbright, all as floats
    if protocol == PROTOCOL_NEHAHRAMOVIE && bits & U_EXTEND1 != 0 {
        let mut float = || take(msg).map_or(-1.0, f32::from_le_bytes);
        let version = int_of(float());
        let alpha = int_of(float() * 255.0);
        if version == 2 && int_of(float()) != 0 {
            s.effects |= EF_FULLBRIGHT;
        }
        s.alpha = match alpha {
            ..0 => 0,
            0 | 255.. => 255,
            a => a as u8,
        };
    }
    (*ent).state_previous = (*ent).state_current;
    (*ent).state_current = s;
    if s.active == ACTIVE_NETWORK {
        move_states(cl, ent);
        *(*cl).entities_active.offset(num as isize) = 1;
    }
    if msg.badread {
        xrs_ents_error(c"EntityFrameQuake_ReadEntity: read error".as_ptr());
    }
}

/// EntityFrameQuake_ISeeDeadEntities: removes the entities that weren't in this frame
///
/// # Safety
/// `cl` is the client's state.
#[no_mangle]
pub unsafe extern "C" fn xrs_entquake_dead(cl: *mut client_state_t) {
    let last = (*cl).lastquakeentity;
    if last == 0 {
        return;
    }
    (*cl).lastquakeentity = 0;
    for num in 0..=last.min(MAX_EDICTS - 1) as usize {
        if (*cl).isquakeentity[num] == 0 {
            continue;
        }
        let state = core::ptr::addr_of_mut!((*(*cl).entities.add(num)).state_current);
        let active = (*cl).entities_active.add(num);
        if *active != 0 && (*state).time == (*cl).mtime[0] {
            (*cl).isquakeentity[num] = 1;
            (*cl).lastquakeentity = num as c_int;
        } else {
            (*cl).isquakeentity[num] = 0;
            *active = 0;
            *state = DEFAULT;
            (*state).number = num as u16;
        }
    }
}

/// EntityFrameQuake_WriteFrame: as many updates as there is room for; whether there were any
///
/// # Safety
/// `msg` is a valid buffer (see `get_space`); `states` has `numstates` pointers to states whose numbers are edicts
/// of the server's program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_entquake_write(
    msg: *mut sizebuf_t,
    maxsize: c_int,
    numstates: c_int,
    states: *const *const entity_state_t,
    prog: *const prvm_prog_t,
    protocol: Protocol,
    developer: c_int,
) -> bool {
    let msg = &mut *msg;
    let movie = protocol == PROTOCOL_NEHAHRAMOVIE;
    let mut data = [0u8; 128];
    let mut buf = scratch(&mut data);
    let mut success = false;
    for &s in state_list(states, numstates) {
        if has_sendentity(prog, s.number as c_int) {
            continue;
        }
        let baseline = &(*(*(*prog).edicts.add(s.number as usize)).priv_.server).baseline;
        let bits = update_bits(s, baseline, protocol);
        let has = |b: c_uint| bits & b != 0;
        buf.cursize = 0;
        // (128 bytes are more than twice the longest update, so there is room for all of it)
        let mut w = Writer::<true> { sb: &mut buf };
        w.byte(bits as u8);
        if has(U_MOREBITS) {
            w.byte((bits >> 8) as u8);
        }
        if !movie {
            if has(U_EXTEND1) {
                w.byte((bits >> 16) as u8);
            }
            if has(U_EXTEND2) {
                w.byte((bits >> 24) as u8);
            }
        }
        if has(U_LONGENTITY) {
            w.short(s.number);
        } else {
            w.byte(s.number as u8);
        }
        if has(U_MODEL) {
            if is_bjp(protocol) {
                w.short(s.modelindex);
            } else {
                w.byte(s.modelindex as u8);
            }
        }
        for (bit, value) in [(U_FRAME, s.frame as u8), (U_COLORMAP, s.colormap), (U_SKIN, s.skin), (U_EFFECTS, s.effects as u8)] {
            if has(bit) {
                w.byte(value);
            }
        }
        for (i, (origin, angle)) in [(U_ORIGIN1, U_ANGLE1), (U_ORIGIN2, U_ANGLE2), (U_ORIGIN3, U_ANGLE3)].into_iter().enumerate() {
            if has(origin) {
                xrs_msg_write_coord(w.sb, s.origin[i], protocol);
            }
            if has(angle) {
                xrs_msg_write_angle(w.sb, s.angles[i], protocol);
            }
        }
        // the C's bound(0, x, 7), of values that are never negative
        let c = |v: u8, scale: f32, max: f32| boundf(0.0, v as f32 * scale, max) as c_int;
        let colormod = c(s.colormod[0], 7.0 / 32.0, 7.0) << 5 | c(s.colormod[1], 7.0 / 32.0, 7.0) << 2 | c(s.colormod[2], 3.0 / 32.0, 3.0);
        for (bit, value) in [
            (U_ALPHA, s.alpha),
            (U_SCALE, s.scale),
            (U_EFFECTS2, (s.effects >> 8) as u8),
            (U_GLOWSIZE, s.glowsize),
            (U_GLOWCOLOR, s.glowcolor),
            (U_COLORMOD, colormod as u8),
            (U_FRAME2, (s.frame >> 8) as u8),
            (U_MODEL2, (s.modelindex >> 8) as u8),
        ] {
            if has(bit) {
                w.byte(value);
            }
        }
        if movie && has(U_EXTEND1) {
            let fullbright = s.effects & EF_FULLBRIGHT != 0;
            w.float(if fullbright { 2.0 } else { 1.0 });
            w.float(match s.alpha {
                0 => 0.0,
                255 => 1.0,
                a => a as f32 * (1.0 / 255.0),
            });
            if fullbright {
                w.float(1.0);
            }
        }
        if msg.cursize + buf.cursize > maxsize {
            break;
        }
        let start = msg.cursize;
        append(msg, core::slice::from_raw_parts(buf.data, buf.cursize as usize));
        success = true;
        sent(developer, msg, start, s.number as c_int, bits);
    }
    success
}

/// the bits for what is different from the baseline, and those that describe the encoding
fn update_bits(s: &entity_state_t, baseline: &entity_state_t, protocol: Protocol) -> c_uint {
    let flag = |f: c_int| s.flags as c_int & f != 0;
    let mut bits = U_SIGNAL;
    for (bit, set) in [
        (U_LONGENTITY, s.number >= 256),
        (U_STEP, flag(RENDER_STEP)),
        (U_VIEWMODEL, flag(RENDER_VIEWMODEL)),
        (U_GLOWTRAIL, flag(RENDER_GLOWTRAIL)),
        (U_EXTERIORMODEL, flag(RENDER_EXTERIORMODEL)),
        (U_ORIGIN1, baseline.origin[0] != s.origin[0]),
        (U_ORIGIN2, baseline.origin[1] != s.origin[1]),
        (U_ORIGIN3, baseline.origin[2] != s.origin[2]),
        (U_ANGLE1, baseline.angles[0] != s.angles[0]),
        (U_ANGLE2, baseline.angles[1] != s.angles[1]),
        (U_ANGLE3, baseline.angles[2] != s.angles[2]),
        (U_COLORMAP, baseline.colormap != s.colormap),
        (U_SKIN, baseline.skin != s.skin),
        (U_FRAME, baseline.frame != s.frame),
        (U_FRAME2, baseline.frame != s.frame && s.frame & 0xff00 != 0),
        (U_EFFECTS, baseline.effects != s.effects),
        (U_EFFECTS2, baseline.effects != s.effects && s.effects & 0xff00 != 0),
        (U_MODEL, baseline.modelindex != s.modelindex),
        (U_MODEL2, baseline.modelindex != s.modelindex && s.modelindex & 0xff00 != 0 && !is_bjp(protocol)),
        (U_ALPHA, baseline.alpha != s.alpha),
        (U_SCALE, baseline.scale != s.scale),
        (U_GLOWSIZE, baseline.glowsize != s.glowsize),
        (U_GLOWCOLOR, baseline.glowcolor != s.glowcolor),
        (U_COLORMOD, baseline.colormod != s.colormod),
    ] {
        if set {
            bits |= bit;
        }
    }
    // without the extensions
    if protocol == PROTOCOL_QUAKE || protocol == PROTOCOL_NEHAHRAMOVIE {
        bits &= 0x7fff;
    }
    if protocol == PROTOCOL_NEHAHRAMOVIE && (s.alpha != 255 || s.effects & EF_FULLBRIGHT != 0) {
        bits |= U_EXTEND1;
    }
    // the bits that announce another byte
    if bits >= 1 << 24 {
        bits |= U_EXTEND2;
    }
    if bits >= 1 << 16 {
        bits |= U_EXTEND1;
    }
    if bits >= 1 << 8 {
        bits |= U_MOREBITS;
    }
    bits
}
