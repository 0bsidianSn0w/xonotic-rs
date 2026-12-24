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

//! CL_NewParticlesFromEffectinfo: spawns the entries of an effect.
//!
//! Faster than the C by going only to the entries of the effect, by computing the directions an effect needs once for
//! all its entries, and only if an entry has relative offsets, and by leaving an entry before all that if it is not
//! yet due for a particle (trails are drawn every frame and often add only a fraction).

use super::decal::{at_point, Decal};
use super::effects::{effects, Info, BASIS, FORCENEAREST, NAMES, NOTUNDERWATER, UNDERWATER};
use super::env::{on, value, Env, Light};
use super::random::{between, in_sphere, lhrandom, Range};
use super::spawn::{immediate_blood_stain, new_particle, pick, New, HBEAM, PLAIN};
use super::verts::sin_cos;
use super::*;

const WATER_SLIME: c_int = 2 | 4;

/// The arguments of CL_ParticleTrail and CL_ParticleBox, xrs_particlespawn_t. `org` and `vel` are the corners of
/// boxes, or `org` the ends of a trail.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Spawn {
    pub org: [[f32; 3]; 2],
    pub vel: [[f32; 3]; 2],
    /// null, or the color multipliers to choose between
    pub tint: *const [[f32; 4]; 2],
    /// null, or where the entity keeps what is left of its trail's length
    pub trail_time: *mut f32,
    pub effect: c_int,
    pub count: f32,
    pub palettecolor: c_int,
    pub fade: f32,
    pub dlight: bool,
    pub particles: bool,
    pub trail: bool,
}

/// VectorLerp(a, 0.5, b), which adds in double
#[inline]
pub fn middle<const N: usize>(a: &[f32; N], b: &[f32; N]) -> [f32; N] {
    core::array::from_fn(|k| (a[k] as f64 + 0.5 * (b[k] - a[k]) as f64) as f32)
}

/// VectorMAM(0.5f, a, 0.5f, b), which adds in float
#[inline]
pub fn half_sum(a: &[f32; 3], b: &[f32; 3]) -> [f32; 3] {
    core::array::from_fn(|k| 0.5 * a[k] + 0.5 * b[k])
}

/// forward, right and up
type Basis = [[f32; 3]; 3];

/// AnglesFromVectors without an up vector, and AngleVectors
#[inline(never)]
fn basis(dir: &[f32; 3]) -> Basis {
    use core::f64::consts::PI;
    let (pitch, yaw) = if dir[0] == 0.0 && dir[1] == 0.0 {
        ((if dir[2] > 0.0 { -PI * 0.5 } else { PI * 0.5 }) as f32, 0.0)
    } else {
        let level = ((dir[0] * dir[0] + dir[1] * dir[1]) as f64).sqrt();
        (-(dir[2] as f64).atan2(level) as f32, (dir[1] as f64).atan2(dir[0] as f64) as f32)
    };
    let degrees = |a: f32| {
        let a = (a as f64 * (180.0 / PI)) as f32;
        if a < 0.0 { a + 360.0 } else { a }
    };
    let (sy, cy) = sin_cos(degrees(yaw) as f64 * (PI * 2.0 / 360.0));
    let (sp, cp) = sin_cos(degrees(pitch) as f64 * (PI * 2.0 / 360.0));
    [[cp * cy, cp * sy, -sp], [sy, -cy, 0.0], [sp * cy, sp * sy, cp]].map(|v| v.map(|f| f as f32))
}

/// VectorMAMAM: `o` along forward, right and up
#[inline]
fn along(o: &[f32; 3], b: &Basis) -> [f32; 3] {
    core::array::from_fn(|k| o[0] * b[0][k] + o[1] * b[1][k] + o[2] * b[2][k])
}

/// VectorMAMAMAM: `p` + `o` along forward, right and up
#[inline]
fn offset(p: &[f32; 3], o: &[f32; 3], b: &Basis) -> [f32; 3] {
    core::array::from_fn(|k| p[k] + o[0] * b[0][k] + o[1] * b[1][k] + o[2] * b[2][k])
}

/// what the entries of an effect share
struct Shared {
    /// middle of the origins
    center: [f32; 3],
    /// mean of the velocities; their basis when an entry needed it
    velocity: [f32; 3],
    velocity_basis: Option<Basis>,
    /// length and direction of the trail; the basis when an entry needed it
    length: f32,
    dir: [f32; 3],
    dir_basis: Option<Basis>,
    avgtint: [f32; 4],
}

impl Shared {
    fn velocity_basis(&mut self) -> &Basis {
        self.velocity_basis.get_or_insert_with(|| basis(&self.velocity))
    }
    fn dir_basis(&mut self) -> &Basis {
        self.dir_basis.get_or_insert_with(|| basis(&self.dir))
    }
}

/// (int)lhrandom(a, b) of two ints, at most b - 1
#[inline(always)]
unsafe fn one_between(r: [c_int; 2]) -> c_int {
    double_to_int(lhrandom(r[0] as f64, r[1].wrapping_sub(r[0]) as f64)).min(r[1].wrapping_sub(1))
}

unsafe fn light(e: &Env, s: &Spawn, info: &Info, trail: bool, x: &Shared) {
    let t = &x.avgtint;
    let l = Light {
        org: if trail { s.org[1] } else { x.center },
        radius: info.lightradiusstart,
        color: core::array::from_fn(|k| info.lightcolor[k] * t[k] * t[3]),
        decay: info.lightradiusfade,
        lifetime: info.lighttime,
        corona: info.lightcorona[0],
        coronasize: info.lightcorona[1],
        ambient: 0.0,
        diffuse: 1.0,
        specular: 1.0,
        cubemapnum: info.lightcubemapnum,
        nearest: info.flags & FORCENEAREST != 0,
        shadow: info.lightshadow,
    };
    if info.lighttime > 0.0 && info.lightradiusfade > 0.0 {
        // light flash (explosion, etc), called when the effect starts
        (e.lightflash)(&l);
    } else {
        // glowing entity, called by CL_LinkNetworkEntity
        (e.lightscene)(&l);
    }
}

/// whether the settings allow this type
#[inline]
unsafe fn allowed(e: &Env, kind: c_int) -> bool {
    on(e.particles_on)
        && match kind as u8 {
            PT_SMOKE => on(e.smoke),
            PT_SPARK => on(e.sparks),
            PT_BUBBLE => on(e.bubbles),
            PT_BLOOD => on(e.blood),
            PT_RAIN => on(e.rain),
            PT_SNOW => on(e.snow),
            _ => true,
        }
}

/// The kinds of entry that aren't counted: a decal, or a beam along the trail.
#[inline(never)]
unsafe fn single(e: &Env, s: &Spawn, info: &Info, trail: bool, tex: c_int, staintex: c_int, x: &mut Shared) {
    if info.kind == PT_DECAL as c_int {
        let center = x.center;
        let org = offset(&center, &info.relativeoriginoffset, x.velocity_basis());
        // arguments, from the last one
        let alpha = (between(info.alpha[0], info.alpha[1]) * x.avgtint[3] as f64) as f32;
        let size = pick(info.size[0], info.size[1]);
        at_point(e, &org, info.originjitter[0], &Decal { color: info.color, tex, size, alpha });
    } else if trail {
        let o = along(&info.relativeoriginoffset, x.dir_basis());
        let stainsize = pick(info.stainsize[0], info.stainsize[1]);
        let stainalpha = pick(info.stainalpha[0], info.stainalpha[1]);
        let lifetime = pick(info.time[0], info.time[1]);
        let alpha = pick(info.alpha[0], info.alpha[1]);
        let size = pick(info.size[0], info.size[1]);
        let n = New {
            sortorigin: x.center,
            org: core::array::from_fn(|k| s.org[0][k] + o[k]),
            vel: s.org[1],
            size,
            alpha,
            lifetime,
            stainalpha,
            stainsize,
            qualityreduction: false,
            ..looks(info, tex, staintex)
        };
        new_particle(e, &n, if s.tint.is_null() { None } else { Some(&x.avgtint) });
    }
}

/// what all particles of an entry have in common
#[inline]
fn looks(info: &Info, tex: c_int, staintex: c_int) -> New {
    New {
        color: info.color,
        tex,
        sizeincrease: info.size[2],
        alphafade: info.alpha[2],
        stretch: info.stretchfactor,
        staincolor: info.staincolor,
        staintex,
        blend: info.blend,
        orientation: info.orientation,
        kind: info.kind as u8,
        ..PLAIN
    }
}

/// Spawns the particles of an entry that are due.
#[inline(never)]
unsafe fn many(e: &Env, s: &Spawn, info: &mut Info, trail: bool, mut tex: c_int, staintex: c_int, cnt: f32, x: &mut Shared) {
    let on_line = trail || info.trailspacing > 0.0;
    let bloodstain = (*e.immediatebloodstain).integer;
    let mut stain = !on_line && ((bloodstain >= 1 && info.kind == PT_BLOOD as c_int) || (bloodstain >= 2 && staintex != 0));

    let (mut pos, step) = if trail { (s.org[0], x.length / cnt) } else { (x.center, 0.0) };
    // relative offsets go along the trail, or the velocity. Without them there is only +0 or -0 to add, see
    // Info::needs_basis, unless the direction isn't finite
    let dir = if step == 0.0 { &x.velocity } else { &x.dir };
    let mut velocity = [0.0; 3];
    if info.flags & BASIS != 0 || !dir.iter().all(|v| v.is_finite()) {
        let b = if step == 0.0 { x.velocity_basis() } else { x.dir_basis() };
        pos = offset(&pos, &info.relativeoriginoffset, b);
        velocity = along(&info.relativevelocityoffset, b);
    }

    let random_tex = info.tex[1] > info.tex[0];
    let tint = s.tint.as_ref();
    let mut color = [0.0f32; 4];
    let (vx, vy, vz) = (Range::new(s.vel[0][0], s.vel[1][0]), Range::new(s.vel[0][1], s.vel[1][1]), Range::new(s.vel[0][2], s.vel[1][2]));
    let two = |r: &[f32]| Range::new(r[0], r[1]);
    let (size, alpha, time) = (two(&info.size), two(&info.alpha), two(&info.time));
    let (stainalpha, stainsize) = (two(&info.stainalpha), two(&info.stainsize));
    let (angle, spin) = (two(&info.rotate), two(&info.rotate[2..]));
    let mut n = New {
        sortorigin: x.center,
        gravity: info.gravity,
        bounce: info.bounce,
        airfriction: info.airfriction,
        liquidfriction: info.liquidfriction,
        qualityreduction: info.countabsolute <= 0.0,
        ..looks(info, tex, staintex)
    };
    let mut left = info.accumulator;
    while left >= 1.0 {
        if random_tex {
            tex = one_between(info.tex);
            n.tex = tex;
        }
        if !on_line {
            let [a, b] = &s.org;
            pos[0] = pick(a[0], b[0]);
            pos[1] = pick(a[1], b[1]);
            pos[2] = pick(a[2], b[2]);
        }
        if let Some([a, b]) = tint {
            let f = lhrandom(0.0, 1.0) as f32;
            color = core::array::from_fn(|k| a[k] + f * (b[k] - a[k]));
        }
        let r = in_sphere();
        // the arguments of CL_NewParticle, from the last one
        n.spin = spin.pick() as f32;
        n.angle = angle.pick() as f32;
        n.stainsize = stainsize.pick() as f32;
        n.stainalpha = stainalpha.pick() as f32;
        n.lifetime = time.pick() as f32;
        let vel = |v: f64, k: usize| (v * info.velocitymultiplier as f64 + info.velocityoffset[k] as f64 + (info.velocityjitter[k] * r[k]) as f64 + velocity[k] as f64) as f32;
        n.vel[2] = vel(vz.pick(), 2);
        n.vel[1] = vel(vy.pick(), 1);
        n.vel[0] = vel(vx.pick(), 0);
        n.org = core::array::from_fn(|k| pos[k] + info.originoffset[k] + info.originjitter[k] * r[k]);
        n.alpha = alpha.pick() as f32;
        n.size = size.pick() as f32;
        let part = new_particle(e, &n, if tint.is_some() { Some(&color) } else { None });
        if stain && !part.is_null() {
            stain = false;
            immediate_blood_stain(e, &*part);
        }
        if step != 0.0 {
            pos = core::array::from_fn(|k| pos[k] + step * x.dir[k]);
        }
        left -= 1.0;
    }
    info.accumulator = left;
}

/// one entry of an effect
#[inline]
unsafe fn entry(e: &Env, s: &Spawn, info: &mut Info, underwater: bool, x: &mut Shared) {
    if info.flags & if underwater { NOTUNDERWATER } else { UNDERWATER } != 0 {
        return;
    }
    let on_line = info.trailspacing > 0.0;
    let trail = s.trail || (on_line && on(e.forcetraileffects));
    if info.lightradiusstart > 0.0 && s.dlight {
        light(e, s, info, trail, x);
    }
    if !s.particles {
        return;
    }
    let tex = if info.tex[1] > info.tex[0] { one_between(info.tex) } else { info.tex[0] };
    let staintex = if info.staintex[0] < 0 { info.staintex[0] } else { one_between(info.staintex) };
    if info.kind == PT_DECAL as c_int || info.orientation == HBEAM {
        single(e, s, info, trail, tex, staintex, x);
        return;
    }
    if !allowed(e, info.kind) {
        return;
    }
    let quality = value(e.quality);
    let mut cnt = info.countabsolute;
    cnt += (s.count * info.countmultiplier) * quality;
    // on a trail without `trail` the particles are spawned at the center by count alone
    if trail && on_line {
        cnt += (x.length / info.trailspacing) * quality;
    }
    cnt *= s.fade;
    if cnt == 0.0 {
        return;
    }
    let due = info.accumulator + cnt as f64;
    // bound(0, due, 16384), which makes NaN 0
    info.accumulator = if due >= 0.0 {
        if due < 16384.0 { due } else { 16384.0 }
    } else {
        0.0
    };
    if info.accumulator >= 1.0 {
        many(e, s, info, trail, tex, staintex, cnt, x);
    }
}

/// CL_NewParticlesFromEffectinfo
pub unsafe fn spawn(e: &Env, s: &Spawn) {
    if s.effect < 1 || s.effect as usize >= NAMES || (*e.names.add(s.effect as usize))[0] == 0 {
        (e.dprintf)(c"Unknown effect number %i received from server\n".as_ptr(), s.effect);
        return;
    }
    let fx = effects();
    let mut found = false;
    if !on(e.quake) && (*fx).num > 0 {
        let [a, b] = &s.org;
        let center = middle(a, b);
        let underwater = (e.pointcontents)(center.as_ptr()) & WATER_SLIME != 0;
        let list = (*fx).of(s.effect as usize);
        if !list.is_empty() {
            found = true;
            let dir: [f32; 3] = core::array::from_fn(|k| b[k] - a[k]);
            let dir4 = v4::V4::load3(dir.as_ptr());
            let mut x = Shared {
                center,
                velocity: half_sum(&s.vel[0], &s.vel[1]),
                velocity_basis: None,
                length: (dir4.dot(dir4) as f64).sqrt() as f32,
                dir: v4::normalize(dir4).xyz(),
                dir_basis: None,
                avgtint: s.tint.as_ref().map_or([1.0; 4], |[a, b]| middle(a, b)),
            };
            for &i in list {
                entry(e, s, &mut (*fx).infos[i as usize], underwater, &mut x);
            }
        }
    }
    if !found {
        fallback::spawn(e, s);
    }
}

/// CL_ParticleTrail, CL_ParticleBox and CL_ParticleEffect
///
/// # Safety
/// `e` and `s` as in cl_particles.c
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_effect(e: &Env, s: &Spawn) {
    spawn(e, s);
}
