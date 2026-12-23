// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_ents.c (EntityState_*) and sv_ents5.c (EntityState5_*) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What changed between two entity states, and writing it to a message.

use super::read::*;
use super::*;
use crate::cltrace::c_int as int_of;
use crate::matrix::Matrix4x4;
use crate::msg::buffer::{get_space, put};
use crate::msg::write::{c_int_f64, q_rint};
use crate::msg::{PROTOCOL_DARKPLACES1, PROTOCOL_DARKPLACES2, PROTOCOL_DARKPLACES4};

/// The MSG_Write* functions for single values. With FAST the caller knows that there is room for all of it.
pub(super) struct Writer<'a, const FAST: bool> {
    pub sb: &'a mut sizebuf_t,
}

impl<const FAST: bool> Writer<'_, FAST> {
    #[inline(always)]
    unsafe fn put<const N: usize>(&mut self, bytes: [u8; N]) {
        if FAST {
            debug_assert!(self.sb.maxsize - self.sb.cursize >= N as c_int);
            (self.sb.data.add(self.sb.cursize as usize) as *mut [u8; N]).write_unaligned(bytes);
            self.sb.cursize += N as c_int;
        } else {
            put(self.sb, bytes)
        }
    }
    #[inline(always)]
    pub unsafe fn byte(&mut self, v: u8) {
        self.put([v]);
    }
    #[inline(always)]
    pub unsafe fn short(&mut self, v: u16) {
        self.put(v.to_le_bytes());
    }
    #[inline(always)]
    pub unsafe fn long(&mut self, v: c_int) {
        self.put(v.to_le_bytes());
    }
    #[inline(always)]
    pub unsafe fn float(&mut self, v: f32) {
        self.put(v.to_le_bytes());
    }
    #[inline(always)]
    pub unsafe fn coord13i(&mut self, f: f32) {
        self.short(q_rint((f * 8.0) as f64) as u16);
    }
    #[inline(always)]
    pub unsafe fn coord16i(&mut self, f: f32) {
        self.short(q_rint(f as f64) as u16);
    }
    #[inline(always)]
    pub unsafe fn angle8i(&mut self, f: f32) {
        self.byte(q_rint(f as f64 * (256.0 / 360.0)) as u8);
    }
    #[inline(always)]
    pub unsafe fn angle16i(&mut self, f: f32) {
        self.short(q_rint(f as f64 * (65536.0 / 360.0)) as u16);
    }
    /// the low byte, and each further one if the top bit of the one before is set
    #[inline(always)]
    unsafe fn extend_bits(&mut self, bits: c_uint) {
        let b = bits.to_le_bytes();
        self.byte(b[0]);
        if b[0] & 0x80 != 0 {
            self.byte(b[1]);
            if b[1] & 0x80 != 0 {
                self.byte(b[2]);
                if b[2] & 0x80 != 0 {
                    self.byte(b[3]);
                }
            }
        }
    }
}

/// more than the longest update without a skeleton, in either encoding
const LONGEST: c_int = 96;

/// Appends bytes (SZ_Write).
///
/// # Safety
/// `msg` is a valid buffer (see `get_space`) that `bytes` isn't part of.
#[inline(always)]
pub(super) unsafe fn append(msg: &mut sizebuf_t, bytes: &[u8]) {
    core::ptr::copy_nonoverlapping(bytes.as_ptr(), get_space(msg, bytes.len() as c_int), bytes.len());
}

/// A message under construction in a buffer of the caller, as the C's `buf` in the WriteFrame functions.
#[inline(always)]
pub(super) fn scratch(data: &mut [u8; 128]) -> sizebuf_t {
    sizebuf_t { allowoverflow: false, overflowed: false, data: data.as_mut_ptr(), maxsize: 128, cursize: 0, readcount: 0, badread: false }
}

#[inline(always)]
fn eq3(a: &[f32; 3], b: &[f32; 3]) -> bool {
    a[0] == b[0] && a[1] == b[1] && a[2] == b[2]
}

const E_FLAGS: c_uint = 1 << 14;
const E_TAGATTACHMENT: c_uint = 1 << 27;
const E_LIGHT: c_uint = 1 << 21;
const E_LIGHTSTYLE: c_uint = 1 << 28;
const E_LIGHTPFLAGS: c_uint = 1 << 22;

/// EntityState_DeltaBits: the E_ bits of what is different in `n`
fn delta_bits(o: &entity_state_t, n: &entity_state_t) -> c_uint {
    // from defaults if there was nothing
    let o = if o.active != ACTIVE_NETWORK { &DEFAULT } else { o };
    // C's (unsigned char) of a float: through int
    let angle = |a: f32| int_of(a * (256.0f32 / 360.0)) as u8;
    let mut bits = 0;
    for i in 0..3 {
        bits |= (((n.origin[i] - o.origin[i]).abs() > 1.0 / 256.0) as c_uint) << i;
        bits |= ((angle(n.angles[i]) != angle(o.angles[i])) as c_uint) << (3 + i);
    }
    let low = |a: c_int, b: c_int| (a ^ b) & 0x00ff != 0;
    let high = |a: c_int, b: c_int| (a ^ b) & 0xff00 != 0;
    let (nm, om, nf, of) = (n.modelindex as c_int, o.modelindex as c_int, n.frame as c_int, o.frame as c_int);
    for (bit, changed) in [
        (6, low(nm, om)),
        (17, high(nm, om)),
        (8, low(nf, of)),
        (16, high(nf, of)),
        (9, low(n.effects, o.effects)),
        (18, high(n.effects, o.effects)),
        (12, n.colormap != o.colormap),
        (13, n.skin != o.skin),
        (10, n.alpha != o.alpha),
        (11, n.scale != o.scale),
        (19, n.glowsize != o.glowsize),
        (20, n.glowcolor != o.glowcolor),
        (14, n.flags != o.flags),
        (27, n.tagindex != o.tagindex || n.tagentity != o.tagentity),
        (21, n.light != o.light),
        (28, n.lightstyle != o.lightstyle),
        (22, n.lightpflags != o.lightpflags),
    ] {
        bits |= (changed as c_uint) << bit;
    }
    // the bits that announce another byte
    if bits & 0xff000000 != 0 {
        bits |= 0x00800000;
    }
    if bits & 0x00ff0000 != 0 {
        bits |= 0x00008000;
    }
    if bits & 0x0000ff00 != 0 {
        bits |= 0x00000080;
    }
    bits
}

/// EntityState_WriteFields: the values of a state that `bits` names
#[inline(always)]
unsafe fn write_fields<const FAST: bool>(w: &mut Writer<FAST>, ent: &entity_state_t, bits: c_uint, protocol: Protocol) {
    let has = |bit: u32| bits & 1 << bit != 0;
    // the flags come first, as they change the precision of what follows; in DP2 they had their place further down
    let dp2 = protocol == PROTOCOL_DARKPLACES2;
    if !dp2 && bits & E_FLAGS != 0 {
        w.byte(ent.flags);
    }
    let low = ent.flags as c_int & RENDER_LOWPRECISION != 0;
    for i in 0..3 {
        if has(i) {
            if dp2 || low {
                w.coord16i(ent.origin[i as usize]);
            } else {
                w.float(ent.origin[i as usize]);
            }
        }
    }
    // (not what the reader expects in DP1 to DP4 without LOWPRECISION, but that is how it is)
    let angles8 = (PROTOCOL_DARKPLACES4..=PROTOCOL_DARKPLACES1).contains(&protocol) && low;
    for i in 0..3 {
        if has(3 + i) {
            if angles8 {
                w.angle8i(ent.angles[i as usize]);
            } else {
                w.angle16i(ent.angles[i as usize]);
            }
        }
    }
    for (bit, byte) in [
        (6, ent.modelindex as u8),
        (17, (ent.modelindex >> 8) as u8),
        (8, ent.frame as u8),
        (16, (ent.frame >> 8) as u8),
        (9, ent.effects as u8),
        (18, (ent.effects >> 8) as u8),
        (12, ent.colormap),
        (13, ent.skin),
        (10, ent.alpha),
        (11, ent.scale),
        (19, ent.glowsize),
        (20, ent.glowcolor),
    ] {
        if has(bit) {
            w.byte(byte);
        }
    }
    if dp2 && bits & E_FLAGS != 0 {
        w.byte(ent.flags);
    }
    if bits & E_TAGATTACHMENT != 0 {
        w.short(ent.tagentity);
        w.byte(ent.tagindex);
    }
    if bits & E_LIGHT != 0 {
        for l in ent.light {
            w.short(l);
        }
    }
    if bits & E_LIGHTSTYLE != 0 {
        w.byte(ent.lightstyle);
    }
    if bits & E_LIGHTPFLAGS != 0 {
        w.byte(ent.lightpflags);
    }
}

/// EntityState_WriteUpdate: the entity's number, bits and values if anything is different from `delta`; its number
/// with the top bit if it is gone.
///
/// # Safety
/// `msg` is a valid buffer (see `get_space`).
pub(super) unsafe fn write_update(ent: &entity_state_t, msg: &mut sizebuf_t, delta: &entity_state_t, protocol: Protocol, developer: c_int) {
    let start = msg.cursize;
    let bits = if ent.active == ACTIVE_NETWORK {
        let bits = delta_bits(delta, ent);
        if bits == 0 {
            return;
        }
        if msg.maxsize.wrapping_sub(msg.cursize) >= LONGEST {
            write_fields_of(Writer::<true> { sb: msg }, ent, bits, protocol);
        } else {
            write_fields_of(Writer::<false> { sb: msg }, ent, bits, protocol);
        }
        bits
    } else {
        if delta.active != ACTIVE_NETWORK {
            return;
        }
        put(msg, (ent.number | 0x8000).to_le_bytes());
        0
    };
    sent(developer, msg, start, ent.number as c_int, bits);
}

#[inline(always)]
unsafe fn write_fields_of<const FAST: bool>(mut w: Writer<FAST>, ent: &entity_state_t, bits: c_uint, protocol: Protocol) {
    w.short(ent.number);
    w.extend_bits(bits);
    write_fields(&mut w, ent, bits, protocol);
}

/// The parts of a state that EntityState5_DeltaBits compares exactly, as words: comparing those first is all it takes
/// for the many entities that only moved, or did nothing.
#[inline(always)]
fn words(s: &entity_state_t) -> [u64; 4] {
    // SAFETY: the bytes read are in the state and initialized (no padding below offset 98)
    unsafe {
        let p = s as *const entity_state_t as *const u8;
        let at = |o: usize| (p.add(o) as *const u64).read_unaligned();
        // without the number and internaleffects, which aren't sent
        const NO_NUMBER: u64 = u64::from_ne_bytes([0, 0, 255, 255, 255, 255, 255, 255]);
        const NO_INTERNAL: u64 = u64::from_ne_bytes([255, 255, 0, 255, 255, 255, 255, 255]);
        const { assert!(core::mem::offset_of!(entity_state_t, number) == 52 && core::mem::offset_of!(entity_state_t, light) == 72 && core::mem::offset_of!(entity_state_t, active) == 80) };
        const { assert!(core::mem::offset_of!(entity_state_t, glowcolor) == 88 && core::mem::offset_of!(entity_state_t, internaleffects) == 90 && core::mem::offset_of!(entity_state_t, glowmod) == 95) };
        [at(52) & NO_NUMBER, at(72), at(80), at(88) & NO_INTERNAL]
    }
}

/// EntityState5_DeltaBits: the E5_ bits of what is different in `n`
///
/// # Safety
/// The skeletons of both states are valid or have a null pointer.
#[inline]
pub(super) unsafe fn delta_bits5(o: &entity_state_t, n: &entity_state_t) -> c_int {
    if n.active != ACTIVE_NETWORK {
        return if o.active == ACTIVE_NETWORK { E5_FULLUPDATE } else { 0 };
    }
    let mut bits = 0;
    // floats as floats: 0 equals -0, and a NaN is always a change
    if !eq3(&o.origin, &n.origin) {
        bits |= E5_ORIGIN;
    }
    if !eq3(&o.angles, &n.angles) {
        bits |= E5_ANGLES;
    }
    if o.effects != n.effects {
        bits |= E5_EFFECTS;
    }
    // [54, 60): modelindex, frame, tagentity; [72, 88): light to glowsize; [88, 98): glowcolor to glowmod; and the two that
    // the words leave out
    if words(o) != words(n) || o.glowmod != n.glowmod || o.traileffectnum != n.traileffectnum {
        for (bit, changed) in [
            (E5_FULLUPDATE, o.active != ACTIVE_NETWORK),
            (E5_MODEL, o.modelindex != n.modelindex),
            (E5_FRAME, o.frame != n.frame),
            (E5_SKIN, o.skin != n.skin),
            (E5_FLAGS, o.flags != n.flags),
            (E5_ALPHA, o.alpha != n.alpha),
            (E5_SCALE, o.scale != n.scale),
            (E5_COLORMAP, o.colormap != n.colormap),
            (E5_ATTACHMENT, o.tagentity != n.tagentity || o.tagindex != n.tagindex),
            (E5_LIGHT, o.light != n.light || o.lightstyle != n.lightstyle || o.lightpflags != n.lightpflags),
            (E5_GLOW, o.glowsize != n.glowsize || o.glowcolor != n.glowcolor),
            (E5_COLORMOD, o.colormod != n.colormod),
            (E5_GLOWMOD, o.glowmod != n.glowmod),
            (E5_TRAILEFFECTNUM, o.traileffectnum != n.traileffectnum),
        ] {
            if changed {
                bits |= bit;
            }
        }
    }
    if n.flags as c_int & RENDER_COMPLEXANIMATION != 0 && animation_changed(o, n) {
        bits |= E5_COMPLEXANIMATION;
    }
    bits
}

#[inline]
fn has_skeleton(s: &entity_state_t) -> bool {
    !s.skeletonobject.model.is_null() && !s.skeletonobject.relativetransforms.is_null()
}

unsafe fn animation_changed(o: &entity_state_t, n: &entity_state_t) -> bool {
    // bitwise, as the C's memcmp
    unsafe fn bytes<'a, T>(p: *const T, n: usize) -> &'a [u8] {
        core::slice::from_raw_parts(p as *const u8, n * core::mem::size_of::<T>())
    }
    if has_skeleton(o) != has_skeleton(n) {
        return true;
    }
    if !has_skeleton(o) {
        return bytes(&o.framegroupblend, 1) != bytes(&n.framegroupblend, 1);
    }
    let bones = (*o.skeletonobject.model).num_bones;
    o.modelindex != n.modelindex
        || bones != (*n.skeletonobject.model).num_bones
        || bytes(o.skeletonobject.relativetransforms, bones.max(0) as usize) != bytes(n.skeletonobject.relativetransforms, bones.max(0) as usize)
}

/// What EntityState5_WriteUpdate needs of the server.
#[derive(Clone, Copy)]
pub(super) struct Server {
    pub prog: *const prvm_prog_t,
    /// sv.models
    pub models: *const *mut model_t,
    pub time: f64,
    pub maxclients: c_int,
    pub developer: c_int,
}

/// EntityState5_WriteUpdate: entity `number`, with the fields `changed` names (or just its number with the top bit
/// if it is gone). Nothing for an entity that CSQC networks.
///
/// # Safety
/// `msg` is a valid buffer (see `get_space`); `sv` is the server's; the state's number is one of its edicts and
/// its skeleton is valid or has a null pointer.
pub(super) unsafe fn write_update5(sv: &Server, number: c_int, s: &entity_state_t, changed: c_int, msg: &mut sizebuf_t) {
    let start = msg.cursize;
    if s.active != ACTIVE_NETWORK {
        put(msg, (number as u16 | 0x8000).to_le_bytes());
        return sent(sv.developer, msg, start, s.number as c_int, 0);
    }
    if has_sendentity(sv.prog, s.number as c_int) {
        return;
    }
    let mut bits = changed;
    // full floats for what must be exact, and for what 13.3 bits can't hold: rounded to 1/8 that is from -4096.0625
    // to 4095.9375, both excluded
    let far = |x: f32| x <= -4096.0625 || x >= 4095.9375;
    let low = s.flags as c_int & RENDER_LOWPRECISION != 0;
    if bits & E5_ORIGIN != 0
        && (!low
            || s.exteriormodelforclient != 0
            || s.tagentity != 0
            || s.viewmodelforclient != 0
            || (s.number >= 1 && s.number as c_int <= sv.maxclients)
            || far(s.origin[0])
            || far(s.origin[1])
            || far(s.origin[2]))
    {
        bits |= E5_ORIGIN32;
    }
    if bits & E5_ANGLES != 0 && !low {
        bits |= E5_ANGLES16;
    }
    if bits & E5_MODEL != 0 && s.modelindex >= 256 {
        bits |= E5_MODEL16;
    }
    if bits & E5_FRAME != 0 && s.frame >= 256 {
        bits |= E5_FRAME16;
    }
    if bits & E5_EFFECTS != 0 {
        if s.effects as c_uint & 0xffff0000 != 0 {
            bits |= E5_EFFECTS32;
        } else if s.effects as c_uint & 0xffffff00 != 0 {
            bits |= E5_EFFECTS16;
        }
    }
    if bits as c_uint >= 1 << 8 {
        bits |= E5_EXTEND1;
    }
    if bits as c_uint >= 1 << 16 {
        bits |= E5_EXTEND2;
    }
    if bits as c_uint >= 1 << 24 {
        bits |= E5_EXTEND3;
    }
    if msg.maxsize.wrapping_sub(msg.cursize) >= LONGEST {
        write_fields5(Writer::<true> { sb: msg }, sv, number, s, bits);
    } else {
        write_fields5(Writer::<false> { sb: msg }, sv, number, s, bits);
    }
    sent(sv.developer, msg, start, s.number as c_int, bits as c_uint);
}

#[inline(always)]
unsafe fn write_fields5<const FAST: bool>(mut w: Writer<FAST>, sv: &Server, number: c_int, s: &entity_state_t, bits: c_int) {
    let has = |b: c_int| bits & b != 0;
    w.short(number as u16);
    w.extend_bits(bits as c_uint);
    if has(E5_FLAGS) {
        w.byte(s.flags);
    }
    if has(E5_ORIGIN) {
        for x in s.origin {
            if has(E5_ORIGIN32) {
                w.float(x);
            } else {
                w.coord13i(x);
            }
        }
    }
    if has(E5_ANGLES) {
        for x in s.angles {
            if has(E5_ANGLES16) {
                w.angle16i(x);
            } else {
                w.angle8i(x);
            }
        }
    }
    if has(E5_MODEL) {
        if has(E5_MODEL16) {
            w.short(s.modelindex);
        } else {
            w.byte(s.modelindex as u8);
        }
    }
    if has(E5_FRAME) {
        if has(E5_FRAME16) {
            w.short(s.frame);
        } else {
            w.byte(s.frame as u8);
        }
    }
    if has(E5_SKIN) {
        w.byte(s.skin);
    }
    if has(E5_EFFECTS) {
        if has(E5_EFFECTS32) {
            w.long(s.effects);
        } else if has(E5_EFFECTS16) {
            w.short(s.effects as u16);
        } else {
            w.byte(s.effects as u8);
        }
    }
    if has(E5_ALPHA) {
        w.byte(s.alpha);
    }
    if has(E5_SCALE) {
        w.byte(s.scale);
    }
    if has(E5_COLORMAP) {
        w.byte(s.colormap);
    }
    if has(E5_ATTACHMENT) {
        w.short(s.tagentity);
        w.byte(s.tagindex);
    }
    if has(E5_LIGHT) {
        for l in s.light {
            w.short(l);
        }
        w.byte(s.lightstyle);
        w.byte(s.lightpflags);
    }
    if has(E5_GLOW) {
        w.byte(s.glowsize);
        w.byte(s.glowcolor);
    }
    if has(E5_COLORMOD) {
        s.colormod.into_iter().for_each(|c| w.byte(c));
    }
    if has(E5_GLOWMOD) {
        s.glowmod.into_iter().for_each(|c| w.byte(c));
    }
    if has(E5_COMPLEXANIMATION) {
        if has_skeleton(s) {
            write_skeleton(w.sb, s);
        } else {
            write_animation(&mut w, sv, s);
        }
    }
    if has(E5_TRAILEFFECTNUM) {
        // the skeleton before it may have used up the room there was
        Writer::<false> { sb: w.sb }.short(s.traileffectnum);
    }
}

/// a pose of the whole skeleton: 7 shorts per bone
#[inline(never)]
unsafe fn write_skeleton(sb: &mut sizebuf_t, s: &entity_state_t) {
    let mut w = Writer::<false> { sb };
    let numbones = (*s.skeletonobject.model).num_bones;
    w.byte(4);
    w.short(s.modelindex);
    w.byte(numbones as u8);
    for bone in 0..numbones.max(0) as usize {
        for v in (*(s.skeletonobject.relativetransforms.add(bone) as *const Matrix4x4)).to_bone_pose7s(64.0) {
            w.short(v as u16);
        }
    }
}

/// a blend of one to four animations: up to the last one that has a weight
#[inline(never)]
unsafe fn write_animation<const FAST: bool>(w: &mut Writer<FAST>, sv: &Server, s: &entity_state_t) {
    let b = &s.framegroupblend;
    let model = if s.modelindex > 0 && (s.modelindex as usize) < MAX_MODELS { *sv.models.add(s.modelindex as usize) } else { core::ptr::null_mut() };
    let n = (1..4).rev().find(|&i| b[i].lerp > 0.0).unwrap_or(0) + 1;
    w.byte(n as u8 - 1);
    for b in &b[..n] {
        w.short(b.frame as u16);
    }
    for b in &b[..n] {
        // C's (int) of a double, of which 16 bits are sent
        w.short(c_int_f64(reduce_time(sv.time - b.start, frame_duration(model, b.frame), 65.535) * 1000.0) as u16);
    }
    if n > 1 {
        for b in &b[..n] {
            w.byte(int_of(b.lerp * 255.0) as u8);
        }
    }
}

/// anim_reducetime: shortens a playing time that can't be represented by whole cycles, if two of them fit
fn reduce_time(t: f64, frameduration: f64, maxtime: f64) -> f64 {
    if t < 0.0 {
        0.0
    } else if t <= maxtime || frameduration == 0.0 || maxtime <= 2.0 * frameduration {
        t
    } else {
        t - frameduration * ((t - maxtime) / frameduration).ceil()
    }
}

/// anim_frameduration: how long one cycle of an animation is, 0 if unknown
unsafe fn frame_duration(model: *const model_t, frame: c_int) -> f64 {
    if model.is_null() || (*model).animscenes.is_null() || frame < 0 || frame >= (*model).numframes {
        return 0.0;
    }
    let scene = &*(*model).animscenes.add(frame as usize);
    if scene.framerate != 0.0 {
        (scene.framecount as f32 / scene.framerate) as f64
    } else {
        0.0
    }
}
