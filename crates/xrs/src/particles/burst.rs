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

//! Built-in bursts of particles: explosions, sparks, smoke, cubes, rain, the lights around a "brightfield" entity.

use super::decal::{at_point, Decal};
use super::effect::half_sum;
use super::env::{on, value, Env};
use super::random::{between, in_box_zyx, in_sphere, lhrandom, one_of_8, rand};
use super::spawn::*;
use super::verts::sin_cos;
use super::*;
use core::mem::MaybeUninit;
use core::ptr::null_mut;

const SUPERCONTENTS_SOLID: c_int = 1;
const WATER_SLIME: c_int = 2 | 4;
/// GAME_GOODVSBAD2
pub const GOODVSBAD2: c_int = 8;

// ramp1 and ramp2 of cl_particles.c, the first 4 colors
const RAMP1: [c_int; 4] = [0x6f, 0x6d, 0x6b, 0x69];
const RAMP2: [c_int; 4] = [0x6f, 0x6e, 0x6d, 0x6c];

/// the bullet hole or scorch mark most hits leave
pub unsafe fn mark(e: &Env, org: &[f32; 3], stain: f32, maxdist: f32, size: f32) {
    (e.stain)(org.as_ptr(), stain, 40, 40, 40, 64, 88, 88, 88, 64);
    at_point(e, org, maxdist, &Decal { color: [0xFFFFFF; 2], tex: one_of_8(TEX_BULLETDECAL), size, alpha: 255.0 });
}

/// CL_ParticleExplosion
pub unsafe fn explosion(e: &Env, org: &[f32; 3]) {
    mark(e, org, 96.0, 40.0, 48.0);
    let base = New { sortorigin: *org, org: *org, ..PLAIN };
    let quality = value(e.quality);
    if on(e.quake) {
        let base = New { gravity: 0.05, originjitter: 16.0, velocityjitter: 256.0, lifetime: 5.0, sortorigin: *org, org: *org, ..quake(e) };
        for i in 0..1024 {
            let r = (rand() & 3) as usize;
            let n = if i & 1 != 0 {
                New { kind: PT_EXPLODE, color: [e.color(RAMP1[r]); 2], airfriction: 2.0, ..base }
            } else {
                New { kind: PT_EXPLODE2, color: [e.color(RAMP2[r]); 2], ..base }
            };
            new_plain(e, &n);
        }
    } else if (e.pointcontents)(org.as_ptr()) & WATER_SLIME != 0 {
        if on(e.particles_on) && on(e.bubbles) {
            let mut i = 0;
            while (i as f32) < 128.0 * quality {
                let alpha = pick(128.0, 255.0);
                new_plain(e, &New { kind: PT_BUBBLE, color: [0x404040, 0x808080], tex: TEX_BUBBLE, size: 2.0, alpha, alphafade: 128.0, gravity: -0.125, bounce: 1.5, airfriction: 0.0625, liquidfriction: 0.25, originjitter: 16.0, velocityjitter: 96.0, blend: ADD, ..base });
                i += 1;
            }
        }
    } else if on(e.particles_on) && on(e.sparks) && on(e.explosions_sparks) {
        let mut trace = MaybeUninit::<trace_t>::uninit();
        let mut i = 0;
        while (i as f32) < 512.0 * quality {
            // sparks fly to where a random trace ends; the C tries up to 17 times for one that gets away from a wall
            for _ in 0..17 {
                let v = in_sphere();
                let end: [f32; 3] = core::array::from_fn(|k| org[k] + 128.0 * v[k]);
                (e.traceline)(org.as_ptr(), end.as_ptr(), SUPERCONTENTS_SOLID, false, trace.as_mut_ptr(), null_mut());
                if !(trace.assume_init_ref().fraction < 0.1f32 as f64) {
                    break;
                }
            }
            let end = trace.assume_init_ref().endpos;
            let vel = core::array::from_fn(|k| (end[k] - org[k] as f64) as f32 * 2.0);
            let alpha = pick(0.0, 255.0);
            new_plain(e, &New { kind: PT_SPARK, color: [0x903010, 0xFFD030], alpha, alphafade: 512.0, vel, blend: ADD, orientation: SPARK, ..base });
            i += 1;
        }
    }
    if on(e.explosions_shell) {
        (e.explosion)(org.as_ptr());
    }
}

/// CL_Sparks
pub unsafe fn sparks(e: &Env, org: &[[f32; 3]; 2], vel: &[[f32; 3]; 2], mut count: f32) {
    if !on(e.sparks) {
        return;
    }
    let base = New { sortorigin: half_sum(&org[0], &org[1]), kind: PT_SPARK, color: [e.color(0x68), e.color(0x6f)], size: 0.5, alphafade: 512.0, gravity: 1.0, velocityjitter: 64.0, blend: ADD, orientation: SPARK, ..PLAIN };
    count *= value(e.quality);
    while count > 0.0 {
        count -= 1.0;
        // arguments, from the last one
        let z = (between(vel[0][2], vel[1][2]) + (*e.gravity * 0.1) as f64) as f32;
        let y = pick(vel[0][1], vel[1][1]);
        let x = pick(vel[0][0], vel[1][0]);
        let org = in_box_zyx(&org[0], &org[1]);
        let alpha = pick(64.0, 255.0);
        new_plain(e, &New { org, vel: [x, y, z], alpha, ..base });
    }
}

/// CL_Smoke
pub unsafe fn smoke(e: &Env, org: &[[f32; 3]; 2], vel: &[[f32; 3]; 2], mut count: f32) {
    if !on(e.smoke) {
        return;
    }
    let base = New { sortorigin: half_sum(&org[0], &org[1]), kind: PT_SMOKE, color: [0x101010; 2], size: 2.0, sizeincrease: 2.0, alphafade: 256.0, blend: ADD, ..PLAIN };
    count *= value(e.quality);
    while count > 0.0 {
        count -= 1.0;
        let (org, vel) = from_boxes(org, vel);
        let tex = one_of_8(TEX_SMOKE);
        new_plain(e, &New { org, vel, tex, velocityjitter: if count > 0.0 { 16.0 } else { 0.0 }, ..base });
    }
}

/// CL_ParticleExplosion
///
/// # Safety
/// `e` as in cl_particles.c
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_explosion(e: &Env, org: &[f32; 3]) {
    explosion(e, org);
}

/// CL_ParticleExplosion2. The C divides by zero for a `length` of 0; here that is one color.
///
/// # Safety
/// `e` as in cl_particles.c
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_explosion2(e: &Env, org: &[f32; 3], start: c_int, length: c_int) {
    if !on(e.particles_on) {
        return;
    }
    let base = New { sortorigin: *org, org: *org, ..PLAIN };
    let count = 512.0 * value(e.quality);
    let mut i: c_int = 0;
    while (i as f32) < count {
        let color = [e.color(start.wrapping_add(i.checked_rem(length).unwrap_or(0))); 2];
        let n = if on(e.quake) {
            New { color, airfriction: -4.0, liquidfriction: -4.0, originjitter: 16.0, velocityjitter: 256.0, lifetime: 0.3, sortorigin: *org, org: *org, ..quake(e) }
        } else {
            let liquidfriction = pick(1.5, 3.0);
            let airfriction = pick(1.5, 3.0);
            let size = pick(0.5, 1.5);
            New { color, size, alphafade: 512.0, airfriction, liquidfriction, originjitter: 8.0, velocityjitter: 192.0, ..base }
        };
        new_plain(e, &n);
        i += 1;
    }
}

/// CL_ParticleCube. For a negative count the C goes on until the number wraps around; here that is none.
///
/// # Safety
/// `e` as in cl_particles.c
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_cube(e: &Env, mins: &[f32; 3], maxs: &[f32; 3], dir: &[f32; 3], count: c_int, colorbase: c_int, gravity: f32, randomvel: f32) {
    if !on(e.particles_on) {
        return;
    }
    let base = New { sortorigin: half_sum(mins, maxs), vel: *dir, size: 2.0, alphafade: 128.0, gravity, velocityjitter: randomvel, ..PLAIN };
    for _ in 0..v4::c_int(count as f32 * value(e.quality)) {
        let color = [e.color(colorbase.wrapping_add(rand() & 3)); 2];
        let org = in_box_zyx(mins, maxs);
        new_plain(e, &New { org, color, ..base });
    }
}

/// CL_ParticleRain: `kind` 0 is rain, 1 snow. `floor` and `ceiling` are the world's lowest and highest point. A
/// negative count is as in xrs_particle_cube.
///
/// # Safety
/// `e` as in cl_particles.c, `floor` and `ceiling` both null without a world
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_rain(e: &Env, mins: &[f32; 3], maxs: &[f32; 3], dir: &[f32; 3], count: c_int, colorbase: c_int, kind: c_int, floor: *const f32, ceiling: *const f32) {
    if !on(e.particles_on) {
        return;
    }
    let max1 = |v: f32| if 1.0 > v { 1.0 } else { v };
    let ahead = dir[2] as f64 * 0.1;
    let (minz, maxz, mut lifetime) = if dir[2] < 0.0 {
        // falling
        (((maxs[2] as f64) + ahead) as f32, maxs[2], 30.0)
    } else {
        // rising??
        (mins[2], ((maxs[2] as f64) + ahead) as f32, 30.0)
    };
    if dir[2] < 0.0 {
        if let Some(floor) = floor.as_ref() {
            lifetime = (maxz - floor) / max1(-dir[2]);
        }
    } else if let Some(ceiling) = ceiling.as_ref() {
        lifetime = (ceiling - minz) / max1(dir[2]);
    }
    let count = v4::c_int(count as f32 * value(e.quality));
    let big = *e.gamemode == GOODVSBAD2;
    let base = New { vel: *dir, bounce: -1.0, lifetime, blend: ADD, ..PLAIN };
    let (n, count, alpha) = match kind {
        0 if !on(e.rain) => return,
        0 => (New { kind: PT_RAIN, size: if big { 20.0 } else { 0.5 }, orientation: SPARK, ..base }, count.wrapping_mul(4), 32.0),
        1 if !on(e.snow) => return,
        1 => (New { kind: PT_SNOW, ..base }, count, 64.0),
        _ => {
            (e.printf)(c"CL_ParticleRain: unknown type %i (0 = rain, 1 = snow)\n".as_ptr(), kind);
            return;
        }
    };
    for _ in 0..count {
        let color = [e.color(colorbase.wrapping_add(rand() & 3)); 2];
        // one after the other in the C, so x first
        let x = pick(mins[0], maxs[0]);
        let y = pick(mins[1], maxs[1]);
        let z = pick(minz, maxz);
        let org = [x, y, z];
        new_plain(e, &New { sortorigin: org, org, color, alpha: lhrandom(alpha, alpha) as f32, ..n });
    }
}

/// CL_EntityParticles: a sphere of particles around an entity, spawned again every frame
///
/// # Safety
/// `e` as in cl_particles.c
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_entity(e: &Env, org: &[f32; 3]) {
    const NORMALS: usize = 162;
    static mut AVELOCITIES: [[f32; 3]; NORMALS] = [[0.0; 3]; NORMALS];
    // don't spawn new ones while paused
    if !on(e.particles_on) || e.now() <= *e.oldtime {
        return;
    }
    let avelocities = &mut *core::ptr::addr_of_mut!(AVELOCITIES);
    if avelocities[0][0] == 0.0 {
        for a in avelocities.iter_mut().flatten() {
            *a = lhrandom(0.0, 2.55) as f32;
        }
    }
    let (dist, beamlength) = (64.0f32, 16.0f64);
    let base = New { sortorigin: *org, kind: PT_ENTITYPARTICLE, color: [e.color(0x6f); 2], ..PLAIN };
    for (i, a) in avelocities.iter().enumerate() {
        let normal = *e.normals.add(i);
        let (sy, cy) = sin_cos((e.now() * a[0] as f64) as f32 as f64);
        let (sp, cp) = sin_cos((e.now() * a[1] as f64) as f32 as f64);
        let turn = [cp * cy, cp * sy, -sp];
        let org = core::array::from_fn(|k| ((org[k] + normal[k] * dist) as f64 + turn[k] * beamlength) as f32);
        new_plain(e, &New { org, ..base });
    }
}
