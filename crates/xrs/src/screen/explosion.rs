// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_explosion.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Shells of explosions (cl_particles_explosions_shell): spheres of 81 points that grow and flatten against walls.

use crate::shadow::{dot, ma};
use crate::sys::cvar_t;
use core::ffi::c_int;

const GRID: usize = 8;
pub const VERTS: usize = (GRID + 1) * (GRID + 1);
pub const TRIS: usize = GRID * GRID * 2;
/// the texture's width and height
const SIZE: usize = 128;

/// `explosion_t`
#[repr(C)]
pub struct Explosion {
    starttime: f32,
    endtime: f32,
    time: f32,
    alpha: f32,
    fade: f32,
    origin: [f32; 3],
    vert: [[f32; 3]; VERTS],
    vertvel: [[f32; 3]; VERTS],
    clipping: bool,
}
const _: () = assert!(size_of::<Explosion>() == 1980);

/// `xrs_explosion_shape_t`: the sphere, the same for all
#[repr(C)]
pub struct Shape {
    texcoord: [[f32; 2]; VERTS],
    point: [[f32; 3]; VERTS],
    noiseindex: [c_int; VERTS],
    tris: [[u16; 3]; TRIS],
}

/// `xrs_explosion_cvars_t`: how a new one looks
#[repr(C)]
pub struct Cvars {
    lifetime: *const cvar_t,
    alpha_start: *const cvar_t,
    alpha_end: *const cvar_t,
    size_start: *const cvar_t,
    size_end: *const cvar_t,
}

/// CL_TraceLine through the solid world: where it ends (and at 3 the fraction), and the normal of what it hit
pub type Trace = unsafe extern "C" fn(start: *const f32, end: *const f32, end_and_fraction: *mut [f64; 4], normal: *mut [f32; 3]);

/// R_ExplosionVert
fn vertex(shape: &mut Shape, column: usize, row: usize) -> u16 {
    // the poles are one position
    let column = if row == 0 || row == GRID { 0 } else { column };
    let i = row * (GRID + 1) + column;
    let pi = core::f64::consts::PI;
    let yaw = (column as f64 / GRID as f64 * pi * 2.0) as f32 as f64;
    let pitch = ((row as f64 / GRID as f64 - 0.5) * pi) as f32 as f64;
    shape.point[i] = [(yaw.cos() * pitch.cos()) as f32, (yaw.sin() * pitch.cos()) as f32, (1.0 * -pitch.sin()) as f32];
    shape.texcoord[i] = [column as f32 / GRID as f32, row as f32 / GRID as f32];
    shape.noiseindex[i] = ((row % GRID) * GRID + column % GRID) as c_int;
    i as u16
}

/// The sphere's points and triangles (R_Explosion_Init).
///
/// # Safety
/// `shape` valid and zeroed.
#[no_mangle]
pub unsafe extern "C" fn xrs_explosion_shape(shape: *mut Shape) {
    let shape = &mut *shape;
    for y in 0..GRID {
        for x in 0..GRID {
            let i = (y * GRID + x) * 2;
            shape.tris[i] = [vertex(shape, x, y), vertex(shape, x + 1, y), vertex(shape, x, y + 1)];
            shape.tris[i + 1] = [vertex(shape, x + 1, y), vertex(shape, x + 1, y + 1), vertex(shape, x, y + 1)];
        }
    }
}

/// The texture (BGRA) from three images of noise (r_explosion_start).
///
/// # Safety
/// All valid and apart from each other.
#[no_mangle]
pub unsafe extern "C" fn xrs_explosion_texture(noise: *const [[u8; SIZE * SIZE]; 3], data: *mut [[u8; 4]; SIZE * SIZE]) {
    let [n1, n2, n3] = &*noise;
    let byte = |v: i32| v.clamp(0, 255) as u8;
    for (i, out) in (*data).iter_mut().enumerate() {
        let j = n1[i] as i32 * n2[i] as i32 * 3 / 256 - 128;
        *out = [byte(j * 128 / 256), byte(j * 256 / 256), byte(j * 512 / 256), byte(n3[i] as i32 * 3 - 128)];
    }
}

unsafe fn traced(trace: Trace, start: &[f32; 3], end: &[f32; 3]) -> ([f32; 3], f64, [f32; 3]) {
    let (mut e, mut normal) = ([0.0; 4], [0.0; 3]);
    trace(start.as_ptr(), end.as_ptr(), &mut e, &mut normal);
    ([e[0] as f32, e[1] as f32, e[2] as f32], e[3], normal)
}

/// R_NewExplosion, once a free one is found: `e`, the one at `index`
///
/// # Safety
/// All valid; `noise` has 64 bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_explosion_new(e: *mut Explosion, index: c_int, org: *const [f32; 3], time: f64, clipping: bool, c: *const Cvars, shape: *const Shape, noise: *const [u8; GRID * GRID], trace: Trace) {
    let (e, shape, noise, c) = (&mut *e, &*shape, &*noise, &*c);
    let lifetime = (*c.lifetime).value;
    let (alpha, size) = ((*c.alpha_start).value, (*c.size_start).value);
    e.starttime = time as f32;
    e.endtime = (time + lifetime as f64) as f32;
    e.time = e.starttime;
    e.alpha = alpha;
    e.fade = (alpha - (*c.alpha_end).value) / lifetime;
    e.clipping = clipping;
    e.origin = *org;
    for j in 0..VERTS {
        let point = &shape.point[j];
        let n = ((noise[shape.noiseindex[j] as usize & 63] as f32 * (1.0 / 255.0)) as f64 + 0.5) as f32;
        let dist = n * size;
        e.vert[j] = ma(&e.origin, dist, point);
        let speed = n * ((*c.size_end).value - size) / lifetime;
        e.vertvel[j] = point.map(|p| p * speed);
        if clipping {
            let end = traced(trace, &e.origin, &e.vert[j]).0;
            // the C puts it at the explosion's own index instead of the point's
            e.vert[index as usize % VERTS] = end;
        }
    }
}

/// whether no velocity is 0
fn all_moving(vel: &[[f32; 3]]) -> bool {
    #[cfg(target_arch = "x86_64")]
    // Safety: SSE2 is part of x86-64; the 4 floats read for each vector end with it, so the first one is separate
    unsafe {
        use core::arch::x86_64::*;
        let zero = _mm_setzero_ps();
        let flat = vel.as_flattened().as_ptr();
        // negative once there was one without a component that isn't 0
        let mut still = 0;
        for i in 1..vel.len() {
            let moves = _mm_movemask_ps(_mm_cmpneq_ps(_mm_loadu_ps(flat.add(i * 3 - 1)), zero)) & 14;
            still |= moves - 1;
        }
        still >= 0 && vel.first().is_none_or(|v| *v != [0.0; 3])
    }
    #[cfg(not(target_arch = "x86_64"))]
    vel.iter().all(|v| *v != [0.0; 3])
}

/// R_MoveExplosion: fades, grows, slides along walls.
///
/// # Safety
/// `e` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_explosion_move(e: *mut Explosion, time: f64, trace: Trace) {
    let e = &mut *e;
    let frametime = (time - e.time as f64) as f32;
    e.time = time as f32;
    e.alpha -= e.fade * frametime;
    if e.alpha < 0.0 || time > e.endtime as f64 {
        e.alpha = 0.0;
        return;
    }
    if e.clipping {
        for (vert, vel) in e.vert.iter_mut().zip(&mut e.vertvel) {
            if *vel == [0.0; 3] {
                continue;
            }
            let (stop, fraction, normal) = traced(trace, vert, &ma(vert, frametime, vel));
            if fraction < 1.0 {
                // along the wall
                *vel = ma(vel, -dot(vel, &normal), &normal);
            }
            *vert = stop;
        }
        return;
    }
    // Each pole is one point, the other 8 of its row don't move. All between them do.
    let between = GRID + 1..VERTS - (GRID + 1);
    let fast = all_moving(&e.vertvel[between.clone()]);
    let slow = [0..if fast { between.start } else { VERTS }, if fast { between.end } else { VERTS }..VERTS];
    for i in slow.into_iter().flatten() {
        if e.vertvel[i] != [0.0; 3] {
            e.vert[i] = ma(&e.vert[i], frametime, &e.vertvel[i]);
        }
    }
    if fast {
        for (x, v) in e.vert[between.clone()].as_flattened_mut().iter_mut().zip(e.vertvel[between].as_flattened()) {
            *x += frametime * v;
        }
    }
}
