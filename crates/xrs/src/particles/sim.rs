// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_particles.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The loop of R_DrawParticles: moves, fades, collides and kills the particles and queues the ones in view.
//!
//! Rare things (collision response, the types with their own behavior) are kept out of line, so the common path
//! is short. The PVS test runs after the cheaper distance test; it has no side effects, so the order can't be seen.

use super::v4::{c_int as cvt, normalize, V4};
use super::*;
use core::mem::MaybeUninit;

extern "C" {
    fn rand() -> c_int;
}
#[cfg(windows)]
const RAND_MAX: f64 = 32767.0;
#[cfg(not(windows))]
const RAND_MAX: f64 = 2147483647.0;

const SUPERCONTENTS_SOLID: c_int = 1;
const SUPERCONTENTS_WATER: c_int = 2;
const SUPERCONTENTS_SLIME: c_int = 4;
const SUPERCONTENTS_LAVA: c_int = 8;
const SUPERCONTENTS_NODROP: c_int = 0x80;
const LIQUIDS: c_int = SUPERCONTENTS_WATER | SUPERCONTENTS_SLIME | SUPERCONTENTS_LAVA;
const Q3SURFACEFLAG_NOIMPACT: c_int = 16;
const Q3SURFACEFLAG_NOMARKS: c_int = 32;

/// the types that do more than move and fade, as a bit mask
const SPECIAL: u32 = 1 << PT_RAIN | 1 << PT_SNOW | 1 << PT_BUBBLE | 1 << PT_BLOOD | 1 << PT_ENTITYPARTICLE | 1 << PT_EXPLODE | 1 << PT_EXPLODE2;

/// The C tests `speed2 < 0.03` in double. The float nearest to 0.03 is below it, so `<=` that float is the same test.
const SLOW: f32 = 0.03;
const _: () = assert!((SLOW as f64) < 0.03);

/// The largest float not above `t`: for any float x, `x > t` and `x <= t` in double are the same tests against this.
fn float_below(t: f64) -> f32 {
    let f = t as f32;
    if f as f64 > t {
        f.next_down()
    } else {
        f
    }
}

/// lhrandom of mathlib.h: `min` + (0..1) * `range`
#[inline]
unsafe fn lhrandom(min: f64, range: f64) -> f64 {
    (rand() as f64 + 0.5) / (RAND_MAX + 1.0) * range + min
}

/// 1 - min(friction * frametime, 1)
#[inline(always)]
fn slowdown(friction: f32, frametime: f32) -> f32 {
    let f = friction * frametime;
    1.0 - if f < 1.0 { f } else { 1.0 }
}

/// the direction a blood splat is projected along
unsafe fn decal_direction(s: &ParticleSim, p: &particle_t, normal: [f32; 3]) -> [f32; 3] {
    if s.bloodsmears {
        normalize(V4::load3(p.vel.as_ptr())).xyz()
    } else {
        normal
    }
}

/// The particle moved from `oldorg` to p.org: collides, bounces, leaves stains and decals. False if it dies.
#[inline(never)]
unsafe fn collide(s: &ParticleSim, p: &mut particle_t, oldorg: &[f32; 3]) -> bool {
    let mask = SUPERCONTENTS_SOLID | if p.typeindex == PT_RAIN || p.typeindex == PT_SNOW { LIQUIDS } else { 0 };
    let mut trace = MaybeUninit::<trace_t>::uninit();
    let mut hitent: c_int = 0;
    (s.traceline)(oldorg.as_ptr(), p.org.as_ptr(), mask, trace.as_mut_ptr(), &mut hitent);
    let trace = trace.assume_init_ref();
    // remove the particle if the trace started in or hit something of SUPERCONTENTS_NODROP, or hit something
    // flagged as NOIMPACT
    if trace.hitq3surfaceflags & Q3SURFACEFLAG_NOIMPACT != 0 || (trace.startsupercontents | trace.hitsupercontents) & SUPERCONTENTS_NODROP != 0 || trace.startsupercontents & SUPERCONTENTS_SOLID != 0 {
        return false;
    }
    p.org = trace.endpos.map(|f| f as f32);
    if !(trace.fraction < 1.0) {
        return true;
    }

    // it hit something
    let normal = trace.plane.__bindgen_anon_1.normal;
    let marks = trace.hitq3surfaceflags & Q3SURFACEFLAG_NOMARKS == 0;
    let rgb = |c: [u8; 3]| c[0] as c_int * 65536 + c[1] as c_int * 256 + c[2] as c_int;
    if p.staintexnum >= 0 && marks {
        // blood - splash on solid
        let [r, g, b] = p.staincolor.map(|c| c as c_int);
        let a = cvt(p.stainalpha * p.stainsize * (1.0 / 160.0));
        (s.stain)(p.org.as_ptr(), 16.0, r, g, b, a, r, g, b, a);
        if s.decals {
            // staincolor needs to be inverted for decals!
            let color = 0xFFFFFF ^ rgb(p.staincolor);
            let dir = decal_direction(s, p, normal);
            (s.decal)(hitent, p.org.as_ptr(), dir.as_ptr(), color, color, p.staintexnum as c_int, p.stainsize, p.stainalpha);
        }
    }
    if p.typeindex == PT_BLOOD {
        // staintex < -1 means no stains at all
        if marks && p.staintexnum == -1 {
            let a = cvt(p.alpha * p.size * (1.0 / 80.0));
            (s.stain)(p.org.as_ptr(), 16.0, 64, 16, 16, a, 64, 32, 32, a);
            if s.decals {
                let dir = decal_direction(s, p, normal);
                // the C has both rand() calls in one argument list, which gcc evaluates from the last to the first
                let scale = lhrandom(s.blood_scalemin as f64, (s.blood_scalemax - s.blood_scalemin) as f64);
                let tex = *s.tex_blooddecal.add((rand() & 7) as usize);
                (s.decal)(hitent, p.org.as_ptr(), dir.as_ptr(), rgb(p.color), rgb(p.color), tex, (p.size as f64 * scale) as f32, s.blood_alpha * 768.0);
            }
        }
        return false;
    }
    if p.bounce < 0.0 {
        // bounce -1 means remove on impact
        return false;
    }
    // anything else - bounce off solid
    let vel = V4::load3(p.vel.as_ptr());
    let n = V4::load3(normal.as_ptr());
    let dist = vel.dot(n) * -p.bounce;
    (vel + n.scale(dist)).store3(p.vel.as_mut_ptr());
    true
}

/// The types with behavior of their own. False if the particle dies.
#[inline(never)]
unsafe fn special(s: &ParticleSim, p: &mut particle_t) -> bool {
    match p.typeindex {
        PT_ENTITYPARTICLE => {
            // removes itself after one rendered frame
            if p.time2 != 0.0 {
                return false;
            }
            p.time2 = 1.0;
            true
        }
        PT_BLOOD => (s.pointcontents)(p.org.as_ptr()) & (SUPERCONTENTS_SOLID | SUPERCONTENTS_LAVA | SUPERCONTENTS_NODROP) == 0,
        PT_BUBBLE => (s.pointcontents)(p.org.as_ptr()) & (SUPERCONTENTS_WATER | SUPERCONTENTS_SLIME) != 0,
        PT_RAIN => (s.pointcontents)(p.org.as_ptr()) & (SUPERCONTENTS_SOLID | LIQUIDS) == 0,
        PT_SNOW => {
            if s.time > p.time2 as f64 {
                // snow flutter (y follows x, as in the C)
                p.time2 = (s.time + (rand() & 3) as f64 * 0.1) as f32;
                p.vel[0] = ((p.vel[0] * 0.9) as f64 + lhrandom(-32.0, 64.0)) as f32;
                p.vel[1] = ((p.vel[0] * 0.9) as f64 + lhrandom(-32.0, 64.0)) as f32;
            }
            (s.pointcontents)(p.org.as_ptr()) & (SUPERCONTENTS_SOLID | LIQUIDS) == 0
        }
        PT_EXPLODE => {
            ramp(s, p, s.ramp1, s.frametime * 10.0);
            true
        }
        PT_EXPLODE2 => {
            ramp(s, p, s.ramp2, s.frametime * 15.0);
            true
        }
        _ => true,
    }
}

/// progresses the color of an explosion particle up its ramp; it dies next frame after the last step
unsafe fn ramp(s: &ParticleSim, p: &mut particle_t, ramp: *const c_int, step: f32) {
    p.time2 += step;
    if p.time2 >= 8.0 {
        p.die = -1.0;
    } else {
        // max: the C would read before the table for time2 <= -1 (never spawned that way) or NaN
        let color = *s.palette.add(*ramp.add(cvt(p.time2).max(0) as usize) as usize);
        p.color = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
    }
}

/// One step of `frametime`. False if the particle dies.
#[inline(always)]
unsafe fn step(s: &ParticleSim, p: &mut particle_t, time: f32) -> bool {
    let frametime = s.frametime;
    p.size += p.sizeincrease * frametime;
    p.alpha -= p.alphafade * frametime;
    if p.alpha <= 0.0 || p.die <= time {
        return false;
    }

    if p.orientation != PARTICLE_VBEAM && p.orientation != PARTICLE_HBEAM {
        let org = V4::load3(p.org.as_ptr());
        let mut fall = p.gravity * s.gravity;
        let mut friction = p.airfriction;
        if p.liquidfriction != 0.0 && s.collisions && (s.pointcontents)(p.org.as_ptr()) & LIQUIDS != 0 {
            friction = p.liquidfriction;
            if p.typeindex == PT_BLOOD {
                p.size += frametime * 8.0;
                fall = 0.0; // x - 0 is x, whatever x is
            }
        }
        let mut vel = V4::load3(p.vel.as_ptr()) - V4::new([0.0, 0.0, fall, 0.0]);
        if friction != 0.0 {
            vel = vel.scale(slowdown(friction, frametime));
        }
        let neworg = org + vel.scale(frametime);
        vel.store3(p.vel.as_mut_ptr());
        neworg.store3(p.org.as_mut_ptr());

        let mut speed2 = vel.dot(vel);
        if p.bounce != 0.0 && s.collisions && speed2 != 0.0 {
            if !collide(s, p, &org.xyz()) {
                return false;
            }
            let vel = V4::load3(p.vel.as_ptr());
            speed2 = vel.dot(vel);
        }
        if speed2 <= SLOW {
            // sparks are virtually invisible if very slow, so rather let them go off
            if p.orientation == PARTICLE_SPARK {
                return false;
            }
            p.vel = [0.0; 3];
        }
    }

    SPECIAL >> (p.typeindex & 31) & 1 == 0 || special(s, p)
}

/// CHECKPVSBIT of the leaf at `org`; true if that is outside the world
unsafe fn in_pvs(s: &ParticleSim, org: &[f32; 3]) -> bool {
    let Some(point_in_leaf) = (*s.worldmodel).brush.PointInLeaf else { return true };
    let leaf = point_in_leaf(s.worldmodel, org.as_ptr());
    if leaf.is_null() {
        return true;
    }
    let b = (*leaf).clusterindex;
    b >= 0 && *s.pvsbits.add((b >> 3) as usize) & (1 << (b & 7)) != 0
}

/// The particles to draw, handed to the mesh queue in blocks: one call back into C for many particles. Nothing else
/// the loop calls touches that queue, and a particle doesn't change after its own step, so the delay can't be seen.
struct Queue {
    n: usize,
    list: [MaybeUninit<c_int>; 256],
}

impl Queue {
    /// queues i if `visible`, without a branch on that: it is unpredictable
    #[inline(always)]
    unsafe fn push(&mut self, s: &ParticleSim, i: c_int, visible: bool) {
        self.list[self.n & 255] = MaybeUninit::new(i);
        self.n += visible as usize;
        if self.n == 256 {
            self.flush(s);
        }
    }
    #[cold]
    unsafe fn flush(&mut self, s: &ParticleSim) {
        (s.queue)(s.particles, self.list.as_ptr() as *const c_int, self.n as c_int);
        self.n = 0;
    }
}

/// Steps every particle, keeps free_particle at or below the first free slot, queues what can be seen.
///
/// # Safety
/// `s` as R_DrawParticles fills it: all pointers valid, `*num_particles` particles.
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_sim(s: &ParticleSim) {
    let view = V4::load3(s.vieworigin.as_ptr());
    let forward = V4::load3(s.forward.as_ptr());
    let time = float_below(s.time);
    let mut queue = Queue { n: 0, list: [MaybeUninit::uninit(); 256] };
    let mut i: c_int = 0;
    // reread each time, as the C does
    while i < *s.num_particles {
        let index = i;
        let p = s.particles.offset(index as isize);
        i += 1;
        let used = (*p).typeindex != 0;
        if used && (*p).delayedspawn > time {
            continue;
        }
        if !used || (s.update && !step(s, &mut *p, time)) {
            // don't dirty the cache line of a slot that was free already
            if used {
                (*p).typeindex = 0;
            }
            if *s.free_particle > index {
                *s.free_particle = index;
            }
            continue;
        }
        if !s.draw {
            continue;
        }
        // don't render particles too close to the view (they chew fillrate), behind it (useless) or too far away.
        // further checks to cull to the frustum would be too slow here. beams have no culling
        let org = V4::load3((*p).org.as_ptr());
        let d = org - view;
        let size = (*p).size;
        let near = (org.dot(forward) >= s.nearclip) & (d.dot(d) < s.drawdist2 * (size * size));
        let beam = (*p).typeindex == PT_BEAM;
        let mut visible = beam | !s.useperspective | near;
        if !s.worldmodel.is_null() && visible && !beam {
            visible = in_pvs(s, &(*p).org);
        }
        queue.push(s, index, visible);
    }
    if queue.n > 0 {
        queue.flush(s);
    }
}
