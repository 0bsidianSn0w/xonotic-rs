// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_ents.c (EntityState_ReadExtendBits, EntityState_ReadFields) and cl_ents5.c (EntityState5_ReadUpdate) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! One entity state from a message.
//!
//! A value past the end of the message reads as -1 (as each type makes of it) and sets badread; reading goes on, so
//! a truncated update changes the state in the same way as in the C. Most updates end long before the message does:
//! those are read without checking each value.

use super::*;
use crate::matrix::Matrix4x4;
use crate::msg::buffer::take;
use crate::msg::PROTOCOL_DARKPLACES2;
use crate::skelbuild::from_pose7s;

/// The MSG_Read* functions for single values. With FAST the caller knows that all of it is there.
struct Reader<'a, const FAST: bool> {
    sb: &'a mut sizebuf_t,
}

impl<const FAST: bool> Reader<'_, FAST> {
    #[inline(always)]
    unsafe fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        if FAST {
            debug_assert!(self.sb.cursize - self.sb.readcount >= N as c_int);
            let bytes = (self.sb.data.add(self.sb.readcount as usize) as *const [u8; N]).read_unaligned();
            self.sb.readcount += N as c_int;
            Some(bytes)
        } else {
            take(self.sb)
        }
    }
    /// MSG_ReadByte
    #[inline(always)]
    unsafe fn byte(&mut self) -> c_int {
        self.take::<1>().map_or(-1, |b| b[0] as c_int)
    }
    /// MSG_ReadShort
    #[inline(always)]
    unsafe fn short(&mut self) -> i16 {
        self.take().map_or(-1, i16::from_le_bytes)
    }
    /// MSG_ReadLong
    #[inline(always)]
    unsafe fn long(&mut self) -> c_int {
        self.take().map_or(-1, c_int::from_le_bytes)
    }
    #[inline(always)]
    unsafe fn coord32f(&mut self) -> f32 {
        self.take().map_or(-1.0, f32::from_le_bytes)
    }
    // these scales are exact in float, so the C's double products round to the same
    #[inline(always)]
    unsafe fn coord13i(&mut self) -> f32 {
        self.short() as f32 * 0.125
    }
    #[inline(always)]
    unsafe fn coord16i(&mut self) -> f32 {
        self.short() as f32
    }
    #[inline(always)]
    unsafe fn angle8i(&mut self) -> f32 {
        self.byte() as i8 as f32 * (360.0 / 256.0)
    }
    #[inline(always)]
    unsafe fn angle16i(&mut self) -> f32 {
        self.short() as f32 * (360.0 / 65536.0)
    }
    /// EntityState_ReadExtendBits: as many bytes as the top bit of each says
    #[inline(always)]
    unsafe fn extend_bits(&mut self) -> c_int {
        let mut bits = self.byte();
        if bits & 0x80 != 0 {
            bits |= self.byte() << 8;
            if bits & 0x8000 != 0 {
                bits |= self.byte() << 16;
                if bits & 0x800000 != 0 {
                    bits |= self.byte() << 24;
                }
            }
        }
        bits
    }
}

/// more than the longest update in the E_ encoding (57 bytes) and in the E5_ one without its skeleton (79)
const LONGEST: c_int = 96;

#[inline(always)]
fn has_all(msg: &sizebuf_t) -> bool {
    msg.cursize.wrapping_sub(msg.readcount) >= LONGEST
}

const E_ORIGIN1: c_int = 1 << 0;
const E_ORIGIN2: c_int = 1 << 1;
const E_ORIGIN3: c_int = 1 << 2;
const E_ANGLE1: c_int = 1 << 3;
const E_ANGLE2: c_int = 1 << 4;
const E_ANGLE3: c_int = 1 << 5;
const E_MODEL1: c_int = 1 << 6;
const E_FRAME1: c_int = 1 << 8;
const E_EFFECTS1: c_int = 1 << 9;
const E_ALPHA: c_int = 1 << 10;
const E_SCALE: c_int = 1 << 11;
const E_COLORMAP: c_int = 1 << 12;
const E_SKIN: c_int = 1 << 13;
const E_FLAGS: c_int = 1 << 14;
const E_FRAME2: c_int = 1 << 16;
const E_MODEL2: c_int = 1 << 17;
const E_EFFECTS2: c_int = 1 << 18;
const E_GLOWSIZE: c_int = 1 << 19;
const E_GLOWCOLOR: c_int = 1 << 20;
const E_LIGHT: c_int = 1 << 21;
const E_LIGHTPFLAGS: c_int = 1 << 22;
const E_TAGATTACHMENT: c_int = 1 << 27;
const E_LIGHTSTYLE: c_int = 1 << 28;

/// Reads the changes to a state in the encoding of DP1 to DP4.
///
/// # Safety
/// `msg` is a valid message (see `take`).
pub(super) unsafe fn read_update(e: &mut entity_state_t, msg: &mut sizebuf_t, protocol: Protocol, developer: c_int) {
    let bits = if has_all(msg) { read_fields(e, Reader::<true> { sb: msg }, protocol) } else { read_fields(e, Reader::<false> { sb: msg }, protocol) };
    if developer >= 2 {
        print_fields(e, bits);
    }
}

#[inline(always)]
unsafe fn read_fields<const FAST: bool>(e: &mut entity_state_t, mut r: Reader<FAST>, protocol: Protocol) -> c_int {
    const ORIGIN: [c_int; 3] = [E_ORIGIN1, E_ORIGIN2, E_ORIGIN3];
    const ANGLE: [c_int; 3] = [E_ANGLE1, E_ANGLE2, E_ANGLE3];
    let bits = r.extend_bits();
    // the flags come first, as they change the precision of what follows; in DP2 they had their place further down
    let dp2 = protocol == PROTOCOL_DARKPLACES2;
    if !dp2 && bits & E_FLAGS != 0 {
        e.flags = r.byte() as u8;
    }
    let low = e.flags as c_int & RENDER_LOWPRECISION != 0;
    for i in 0..3 {
        if bits & ORIGIN[i] != 0 {
            e.origin[i] = if dp2 || low { r.coord16i() } else { r.coord32f() };
        }
    }
    let angles16 = (protocol == PROTOCOL_DARKPLACES5 || protocol == PROTOCOL_DARKPLACES6) && !low;
    for i in 0..3 {
        if bits & ANGLE[i] != 0 {
            e.angles[i] = if angles16 { r.angle16i() } else { r.angle8i() };
        }
    }
    if bits & E_MODEL1 != 0 {
        e.modelindex = e.modelindex & 0xff00 | r.byte() as u16;
    }
    if bits & E_MODEL2 != 0 {
        e.modelindex = e.modelindex & 0x00ff | (r.byte() << 8) as u16;
    }
    if bits & E_FRAME1 != 0 {
        e.frame = e.frame & 0xff00 | r.byte() as u16;
    }
    if bits & E_FRAME2 != 0 {
        e.frame = e.frame & 0x00ff | (r.byte() << 8) as u16;
    }
    // (these drop the upper half of the effects, which this encoding has no room for)
    if bits & E_EFFECTS1 != 0 {
        e.effects = e.effects & 0xff00 | r.byte();
    }
    if bits & E_EFFECTS2 != 0 {
        e.effects = e.effects & 0x00ff | (r.byte() << 8);
    }
    if bits & E_COLORMAP != 0 {
        e.colormap = r.byte() as u8;
    }
    if bits & E_SKIN != 0 {
        e.skin = r.byte() as u8;
    }
    if bits & E_ALPHA != 0 {
        e.alpha = r.byte() as u8;
    }
    if bits & E_SCALE != 0 {
        e.scale = r.byte() as u8;
    }
    if bits & E_GLOWSIZE != 0 {
        e.glowsize = r.byte() as u8;
    }
    if bits & E_GLOWCOLOR != 0 {
        e.glowcolor = r.byte() as u8;
    }
    if dp2 && bits & E_FLAGS != 0 {
        e.flags = r.byte() as u8;
    }
    if bits & E_TAGATTACHMENT != 0 {
        e.tagentity = r.short() as u16;
        e.tagindex = r.byte() as u8;
    }
    if bits & E_LIGHT != 0 {
        for l in &mut e.light {
            *l = r.short() as u16;
        }
    }
    if bits & E_LIGHTSTYLE != 0 {
        e.lightstyle = r.byte() as u8;
    }
    if bits & E_LIGHTPFLAGS != 0 {
        e.lightpflags = r.byte() as u8;
    }
    bits
}

/// developer_networkentities 2
#[cold]
#[inline(never)]
unsafe fn print_fields(e: &entity_state_t, bits: c_int) {
    let has = |b: c_int| bits & b != 0;
    let int = |b: c_int, f: &core::ffi::CStr, v: c_int| {
        if has(b) {
            xrs_ents_printf(f.as_ptr(), v)
        }
    };
    let float = |b: c_int, f: &core::ffi::CStr, v: f32| {
        if has(b) {
            xrs_ents_printf(f.as_ptr(), v as f64)
        }
    };
    xrs_ents_printf(c"ReadFields e%i".as_ptr(), e.number as c_int);
    float(E_ORIGIN1, c" E_ORIGIN1 %f", e.origin[0]);
    float(E_ORIGIN2, c" E_ORIGIN2 %f", e.origin[1]);
    float(E_ORIGIN3, c" E_ORIGIN3 %f", e.origin[2]);
    float(E_ANGLE1, c" E_ANGLE1 %f", e.angles[0]);
    float(E_ANGLE2, c" E_ANGLE2 %f", e.angles[1]);
    float(E_ANGLE3, c" E_ANGLE3 %f", e.angles[2]);
    int(E_MODEL1 | E_MODEL2, c" E_MODEL %i", e.modelindex as c_int);
    int(E_FRAME1 | E_FRAME2, c" E_FRAME %i", e.frame as c_int);
    int(E_EFFECTS1 | E_EFFECTS2, c" E_EFFECTS %i", e.effects);
    float(E_ALPHA, c" E_ALPHA %f", e.alpha as f32 / 255.0);
    float(E_SCALE, c" E_SCALE %f", e.scale as f32 / 16.0);
    int(E_COLORMAP, c" E_COLORMAP %i", e.colormap as c_int);
    int(E_SKIN, c" E_SKIN %i", e.skin as c_int);
    int(E_GLOWSIZE, c" E_GLOWSIZE %i", e.glowsize as c_int * 4);
    int(E_GLOWCOLOR, c" E_GLOWCOLOR %i", e.glowcolor as c_int);
    if has(E_LIGHT) {
        xrs_ents_printf(c" E_LIGHT %i:%i:%i:%i".as_ptr(), e.light[0] as c_int, e.light[1] as c_int, e.light[2] as c_int, e.light[3] as c_int);
    }
    int(E_LIGHTPFLAGS, c" E_LIGHTPFLAGS %i", e.lightpflags as c_int);
    if has(E_TAGATTACHMENT) {
        xrs_ents_printf(c" E_TAGATTACHMENT e%i:%i".as_ptr(), e.tagentity as c_int, e.tagindex as c_int);
    }
    int(E_LIGHTSTYLE, c" E_LIGHTSTYLE %i", e.lightstyle as c_int);
    xrs_ents_printf(c"\n".as_ptr());
}

// The E5_ bits. The first byte has what moving entities need; each byte's top bit says that another one follows.
pub(super) const E5_FULLUPDATE: c_int = 1 << 0;
pub(super) const E5_ORIGIN: c_int = 1 << 1;
pub(super) const E5_ANGLES: c_int = 1 << 2;
pub(super) const E5_MODEL: c_int = 1 << 3;
pub(super) const E5_FRAME: c_int = 1 << 4;
pub(super) const E5_SKIN: c_int = 1 << 5;
pub(super) const E5_EFFECTS: c_int = 1 << 6;
pub(super) const E5_EXTEND1: c_int = 1 << 7;
pub(super) const E5_FLAGS: c_int = 1 << 8;
pub(super) const E5_ALPHA: c_int = 1 << 9;
pub(super) const E5_SCALE: c_int = 1 << 10;
pub(super) const E5_ORIGIN32: c_int = 1 << 11;
pub(super) const E5_ANGLES16: c_int = 1 << 12;
pub(super) const E5_MODEL16: c_int = 1 << 13;
pub(super) const E5_COLORMAP: c_int = 1 << 14;
pub(super) const E5_EXTEND2: c_int = 1 << 15;
pub(super) const E5_ATTACHMENT: c_int = 1 << 16;
pub(super) const E5_LIGHT: c_int = 1 << 17;
pub(super) const E5_GLOW: c_int = 1 << 18;
pub(super) const E5_EFFECTS16: c_int = 1 << 19;
pub(super) const E5_EFFECTS32: c_int = 1 << 20;
pub(super) const E5_FRAME16: c_int = 1 << 21;
pub(super) const E5_COLORMOD: c_int = 1 << 22;
pub(super) const E5_EXTEND3: c_int = 1 << 23;
pub(super) const E5_GLOWMOD: c_int = 1 << 24;
pub(super) const E5_COMPLEXANIMATION: c_int = 1 << 25;
pub(super) const E5_TRAILEFFECTNUM: c_int = 1 << 26;

/// Reads the changes to a state in the encoding of DP5 and later (EntityState5_ReadUpdate). `time` is cl.time.
///
/// # Safety
/// `msg` is a valid message (see `take`); `number` is below MAX_EDICTS.
#[inline]
pub(super) unsafe fn read_update5(s: &mut entity_state_t, number: c_int, msg: &mut sizebuf_t, time: f64, developer: c_int) {
    let start = msg.readcount;
    let bits = if has_all(msg) { read_fields5(s, number, Reader::<true> { sb: msg }, time) } else { read_fields5(s, number, Reader::<false> { sb: msg }, time) };
    if developer >= 2 {
        print_fields5(s, number, bits, msg.readcount - start);
    }
}

#[inline(always)]
unsafe fn read_fields5<const FAST: bool>(s: &mut entity_state_t, number: c_int, mut r: Reader<FAST>, time: f64) -> c_int {
    // the extension bits are where the E_ encoding has them
    let bits = r.extend_bits();
    if bits & E5_FULLUPDATE != 0 {
        *s = DEFAULT;
        s.active = ACTIVE_NETWORK;
    }
    if bits & E5_FLAGS != 0 {
        s.flags = r.byte() as u8;
    }
    if bits & E5_ORIGIN != 0 {
        if bits & E5_ORIGIN32 != 0 {
            s.origin = [r.coord32f(), r.coord32f(), r.coord32f()];
        } else {
            s.origin = [r.coord13i(), r.coord13i(), r.coord13i()];
        }
    }
    if bits & E5_ANGLES != 0 {
        if bits & E5_ANGLES16 != 0 {
            s.angles = [r.angle16i(), r.angle16i(), r.angle16i()];
        } else {
            s.angles = [r.angle8i(), r.angle8i(), r.angle8i()];
        }
    }
    if bits & E5_MODEL != 0 {
        s.modelindex = if bits & E5_MODEL16 != 0 { r.short() as u16 } else { r.byte() as u16 };
    }
    if bits & E5_FRAME != 0 {
        s.frame = if bits & E5_FRAME16 != 0 { r.short() as u16 } else { r.byte() as u16 };
    }
    if bits & E5_SKIN != 0 {
        s.skin = r.byte() as u8;
    }
    if bits & E5_EFFECTS != 0 {
        s.effects = if bits & E5_EFFECTS32 != 0 {
            r.long()
        } else if bits & E5_EFFECTS16 != 0 {
            r.short() as u16 as c_int
        } else {
            r.byte()
        };
    }
    if bits & E5_ALPHA != 0 {
        s.alpha = r.byte() as u8;
    }
    if bits & E5_SCALE != 0 {
        s.scale = r.byte() as u8;
    }
    if bits & E5_COLORMAP != 0 {
        s.colormap = r.byte() as u8;
    }
    if bits & E5_ATTACHMENT != 0 {
        s.tagentity = r.short() as u16;
        s.tagindex = r.byte() as u8;
    }
    if bits & E5_LIGHT != 0 {
        for l in &mut s.light {
            *l = r.short() as u16;
        }
        s.lightstyle = r.byte() as u8;
        s.lightpflags = r.byte() as u8;
    }
    if bits & E5_GLOW != 0 {
        s.glowsize = r.byte() as u8;
        s.glowcolor = r.byte() as u8;
    }
    if bits & E5_COLORMOD != 0 {
        for c in &mut s.colormod {
            *c = r.byte() as u8;
        }
    }
    if bits & E5_GLOWMOD != 0 {
        for c in &mut s.glowmod {
            *c = r.byte() as u8;
        }
    }
    if bits & E5_COMPLEXANIMATION != 0 {
        read_animation(s, number, &mut r, time);
    }
    if bits & E5_TRAILEFFECTNUM != 0 {
        // the skeleton before it may have used up what was known to be there
        s.traileffectnum = Reader::<false> { sb: r.sb }.short() as u16;
    }
    bits
}

/// E5_COMPLEXANIMATION: a blend of one to four animations, or a pose of the whole skeleton
#[inline(never)]
unsafe fn read_animation<const FAST: bool>(s: &mut entity_state_t, number: c_int, r: &mut Reader<FAST>, time: f64) {
    match r.byte() {
        // all frames, then how long each has been playing (ms), then the weights
        n @ 0..=3 => {
            let n = n as usize + 1;
            s.framegroupblend = DEFAULT.framegroupblend;
            for b in &mut s.framegroupblend[..n] {
                b.frame = r.short() as c_int;
            }
            for b in &mut s.framegroupblend[..n] {
                b.start = time - (r.short() as u16 as f32 * (1.0f32 / 1000.0)) as f64;
            }
            if n == 1 {
                s.framegroupblend[0].lerp = 1.0;
            } else {
                for b in &mut s.framegroupblend[..n] {
                    b.lerp = r.byte() as f32 * (1.0f32 / 255.0);
                }
            }
        }
        4 => {
            let modelindex = r.short() as c_int;
            let numbones = r.byte();
            let skeleton = xrs_ents_skeleton(number, modelindex, numbones);
            // bone counts are a byte, and -1 past the end of the message: then there are no bones to read
            for bone in 0..numbones.max(0) as usize {
                read_bone(r.sb, (*skeleton).relativetransforms.add(bone));
            }
            s.skeletonobject = *skeleton;
        }
        t => xrs_ents_error(c"E5_COMPLEXANIMATION: Parse error - unknown type %i\n".as_ptr(), t),
    }
}

/// A bone's transform from 7 shorts (origin * 64, and a quaternion).
#[inline(always)]
unsafe fn read_bone(sb: &mut sizebuf_t, out: *mut matrix4x4_t) {
    let pose = match sb.cursize.wrapping_sub(sb.readcount) {
        14.. => take::<14>(sb).map_or([-1; 7], |b| core::array::from_fn(|i| i16::from_le_bytes([b[2 * i], b[2 * i + 1]]))),
        _ => {
            let mut r = Reader::<false> { sb };
            core::array::from_fn(|_| r.short())
        }
    };
    let [x, y, z] = from_pose7s(1.0 / 64.0, &pose);
    *(out as *mut Matrix4x4) = Matrix4x4 { m: [x, y, z, Matrix4x4::IDENTITY.m[3]] };
}

/// developer_networkentities 2
#[cold]
#[inline(never)]
unsafe fn print_fields5(s: &entity_state_t, number: c_int, bits: c_int, bytes: c_int) {
    let has = |b: c_int| bits & b != 0;
    let int = |b: c_int, f: &core::ffi::CStr, v: c_int| {
        if has(b) {
            xrs_ents_printf(f.as_ptr(), v)
        }
    };
    let float3 = |b: c_int, f: &core::ffi::CStr, v: [f32; 3]| {
        if has(b) {
            xrs_ents_printf(f.as_ptr(), v[0] as f64, v[1] as f64, v[2] as f64)
        }
    };
    xrs_ents_printf(c"ReadFields e%i (%i bytes)".as_ptr(), number, bytes);
    float3(E5_ORIGIN, c" E5_ORIGIN %f %f %f", s.origin);
    float3(E5_ANGLES, c" E5_ANGLES %f %f %f", s.angles);
    int(E5_MODEL, c" E5_MODEL %i", s.modelindex as c_int);
    int(E5_FRAME, c" E5_FRAME %i", s.frame as c_int);
    int(E5_SKIN, c" E5_SKIN %i", s.skin as c_int);
    int(E5_EFFECTS, c" E5_EFFECTS %i", s.effects);
    if has(E5_FLAGS) {
        let flags = s.flags as c_int;
        xrs_ents_printf(c" E5_FLAGS %i (".as_ptr(), flags);
        // (the C also looks for SHADOW, LIGHT and NOSELFSHADOW, which are above the byte this is)
        for (bit, name) in [
            (RENDER_STEP, c" STEP"),
            (RENDER_GLOWTRAIL, c" GLOWTRAIL"),
            (RENDER_VIEWMODEL, c" VIEWMODEL"),
            (RENDER_EXTERIORMODEL, c" EXTERIORMODEL"),
            (RENDER_LOWPRECISION, c" LOWPRECISION"),
            (RENDER_COLORMAPPED, c" COLORMAPPED"),
        ] {
            if flags & bit != 0 {
                xrs_ents_printf(name.as_ptr());
            }
        }
        xrs_ents_printf(c")".as_ptr());
    }
    if has(E5_ALPHA) {
        xrs_ents_printf(c" E5_ALPHA %f".as_ptr(), (s.alpha as f32 / 255.0) as f64);
    }
    if has(E5_SCALE) {
        xrs_ents_printf(c" E5_SCALE %f".as_ptr(), (s.scale as f32 / 16.0) as f64);
    }
    int(E5_COLORMAP, c" E5_COLORMAP %i", s.colormap as c_int);
    if has(E5_ATTACHMENT) {
        xrs_ents_printf(c" E5_ATTACHMENT e%i:%i".as_ptr(), s.tagentity as c_int, s.tagindex as c_int);
    }
    if has(E5_LIGHT) {
        let l = s.light.map(|l| l as c_int);
        xrs_ents_printf(c" E5_LIGHT %i:%i:%i:%i %i:%i".as_ptr(), l[0], l[1], l[2], l[3], s.lightstyle as c_int, s.lightpflags as c_int);
    }
    if has(E5_GLOW) {
        xrs_ents_printf(c" E5_GLOW %i:%i".as_ptr(), s.glowsize as c_int * 4, s.glowcolor as c_int);
    }
    float3(E5_COLORMOD, c" E5_COLORMOD %f:%f:%f", s.colormod.map(|c| c as f32 / 32.0));
    float3(E5_GLOWMOD, c" E5_GLOWMOD %f:%f:%f", s.glowmod.map(|c| c as f32 / 32.0));
    if has(E5_COMPLEXANIMATION) {
        xrs_ents_printf(c" E5_COMPLEXANIMATION".as_ptr());
    }
    int(E5_TRAILEFFECTNUM, c" E5_TRAILEFFECTNUM %i", s.traileffectnum as c_int);
    xrs_ents_printf(c"\n".as_ptr());
}
