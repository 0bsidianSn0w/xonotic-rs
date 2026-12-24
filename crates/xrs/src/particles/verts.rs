// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_particles.c, gl_rmain.c (R_CalcBeam_Vertex3f) and mathlib.c (VectorVectors) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The vertex loop of R_DrawParticle_TransparentCallback: each particle becomes a quad (12 position floats, 8
//! texture coordinates, 4 times the same color).
//!
//! Faster than the C by working on whole vectors, by normalizing a quad's two side vectors with one square root
//! and one division instruction, and by prefetching: the list is sorted by distance, so it visits the particles
//! in random order.

use super::v4::{ilength2, normalize, prefetch, V4};
use super::*;

/// how many particles ahead to prefetch
const AHEAD: usize = 6;

/// sin and cos of the same angle. gcc turns the C's sin(a), cos(a) pair into this call too.
#[inline(always)]
pub(crate) fn sin_cos(a: f64) -> (f64, f64) {
    #[cfg(target_os = "linux")]
    {
        extern "C" {
            fn sincos(a: f64, s: *mut f64, c: *mut f64);
        }
        let (mut s, mut c) = (0.0, 0.0);
        // Safety: plain libm function writing the two locals
        unsafe { sincos(a, &mut s, &mut c) };
        (s, c)
    }
    #[cfg(not(target_os = "linux"))]
    (a.sin(), a.cos())
}

/// writes the corners org -right -up, -right +up, +right +up, +right -up
#[inline(always)]
unsafe fn put_quad(v3f: *mut f32, org: V4, right: V4, up: V4) {
    let (l, r) = (org - right, org + right);
    put_corners(v3f, l - up, l + up, r + up, r - up);
}

/// each store overwrites the junk lane of the one before
#[inline(always)]
unsafe fn put_corners(v3f: *mut f32, a: V4, b: V4, c: V4, d: V4) {
    a.store(v3f);
    b.store(v3f.add(3));
    c.store(v3f.add(6));
    d.store3(v3f.add(9));
}

/// R_CalcBeam_Vertex3f: a strip from org1 to org2 turned towards the viewer
#[inline(always)]
unsafe fn put_beam(v3f: *mut f32, view: V4, org1: V4, org2: V4, width: f32) {
    let normal = org2 - org1;
    let right1 = normal.cross(view - org1);
    let right2 = normal.cross(view - org2);
    let (i1, i2) = ilength2(right1.dot(right1), right2.dot(right2));
    let w1 = right1.scale(i1).scale(width);
    let w2 = right2.scale(i2).scale(width);
    put_corners(v3f, org1 + w1, org1 - w1, org2 - w2, org2 + w2);
}

/// VectorVectors
#[inline(always)]
fn vector_vectors(forward: [f32; 3]) -> (V4, V4) {
    let [x, y, z] = forward;
    if x == 0.0 && y == 0.0 {
        return (V4::new([0.0, -1.0, 0.0, 0.0]), V4::new([if z > 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0, 0.0]));
    }
    let right = V4::new([y, -x, 0.0, 0.0]);
    let up = V4::new([-z * x, -z * y, x * x + y * y, 0.0]);
    let (i, j) = ilength2(right.dot(right), up.dot(up));
    (right.scale(i), up.scale(j))
}

/// color of a particle, premultiplied by its alpha; None for an unknown blend mode (the C leaves the old color)
#[inline(always)]
unsafe fn color(v: &ParticleVerts, p: &particle_t, colormultiplier: V4, mut alpha: f32) -> Option<V4> {
    let c = V4::from_u8([p.color[0], p.color[1], p.color[2], 0]);
    match p.blendmode {
        PBLEND_ADD => {
            // additive and modulate can just fade out in fog (this is correct)
            if let Some(fog) = v.fog {
                alpha *= fog(p.org.as_ptr());
            }
            Some((c * colormultiplier).scale(alpha).with_w(0.0))
        }
        PBLEND_ALPHA => {
            let mut c = c * colormultiplier;
            // note: lighting is not cheap!
            if p.typeindex < PT_TOTAL && (*v.types.add(p.typeindex as usize)).lighting {
                let (mut a, mut d) = ([0.0f32; 4], [0.0f32; 4]);
                (v.light)(p.org.as_ptr(), a.as_mut_ptr(), d.as_mut_ptr());
                c = c * (V4::load(a.as_ptr()) + V4::splat(0.25) * V4::load(d.as_ptr()));
            }
            // mix in the fog color
            if let Some(fog) = v.fog {
                let fog = fog(p.org.as_ptr());
                c = c.scale(fog) + V4::load3(v.fogcolor.as_ptr()).scale(1.0 - fog);
            }
            // premultiplied alpha, after fog of course
            Some(c.scale(alpha).with_w(alpha))
        }
        PBLEND_INVMOD => {
            if let Some(fog) = v.fog {
                alpha *= fog(p.org.as_ptr());
            }
            Some(c.scale(alpha * (1.0 / 256.0)).with_w(0.0))
        }
        _ => None,
    }
}

/// Fills vertex3f, texcoord2f and color4f for the particles in `list`, and `batches`: a run of particles is drawn at
/// once if they have the same texture and are all PBLEND_INVMOD or all not.
///
/// # Safety
/// `v` as R_DrawParticle_TransparentCallback fills it: valid particles and tables, `num` valid indices, and room for
/// `num` * 12, 8 and 16 floats and `num` + 1 batches.
#[no_mangle]
pub unsafe extern "C" fn xrs_particle_verts(v: &ParticleVerts) {
    let list = core::slice::from_raw_parts(v.list, v.num.max(0) as usize);
    let forward = V4::load3(v.forward.as_ptr());
    let left = V4::load3(v.left.as_ptr());
    let viewup = V4::load3(v.up.as_ptr());
    let view = V4::load3(v.vieworigin.as_ptr());
    let colormultiplier = V4::load(v.colormultiplier.as_ptr());
    let alphamultiplier = v.colormultiplier[3];
    let dofade = v.fadestart < v.fadeend;
    let faderange = v.fadeend - v.fadestart;

    let mut batches = 0;
    let mut batch = (core::ptr::null_mut(), false);

    for (n, &index) in list.iter().enumerate() {
        if let Some(&ahead) = list.get(n + AHEAD) {
            let q = v.particles.offset(ahead as isize) as *const u8;
            prefetch(q);
            prefetch(q.add(core::mem::size_of::<particle_t>() - 1));
        }
        let p = &*v.particles.offset(index as isize);
        let v3f = v.vertex3f.add(n * 12);
        let t2f = v.texcoord2f.add(n * 8);
        let c4f = v.color4f.add(n * 16);
        // the lanes after org and vel are vel[0] and size: junk that no result uses
        let org = V4::load(p.org.as_ptr());

        let mut alpha = p.alpha;
        if dofade && p.orientation != PARTICLE_VBEAM && p.orientation != PARTICLE_HBEAM {
            let f = (org.dot(forward) - v.fadestart) / faderange;
            alpha *= if 1.0 < f { 1.0 } else { f };
        }
        alpha *= alphamultiplier;
        // ensure alpha multiplier saturates properly
        if alpha > 1.0 {
            alpha = 1.0;
        }
        let c = color(v, p, colormultiplier, alpha).unwrap_or_else(|| V4::load(c4f));
        for k in 0..4 {
            c.store(c4f.add(k * 4));
        }

        let size = p.size * v.size;
        let texture = &*v.textures.add(p.texnum as usize);
        let st = V4::load(texture.st.as_ptr());
        let key = (texture.texture, p.blendmode == PBLEND_INVMOD);
        if n == 0 || key != batch {
            batch = key;
            *v.batches.add(batches) = n as c_int;
            batches += 1;
        }
        match p.orientation {
            PARTICLE_BILLBOARD | PARTICLE_ORIENTED_DOUBLESIDED => {
                // the billboard's right vector is minus the view's left
                let (side, upv, stretch) = if p.orientation == PARTICLE_BILLBOARD {
                    (left, viewup, -p.stretch)
                } else {
                    let (r, u) = vector_vectors(p.vel);
                    (r, u, p.stretch)
                };
                let (right, up) = if p.angle as i32 + p.spin as i32 != 0 {
                    const RAD: f32 = (core::f64::consts::PI / 180.0) as f32;
                    let spinrad = (p.angle as f32 + p.spin as f32 * (v.spintime - p.delayedspawn)) * RAD;
                    let (s, c) = sin_cos(spinrad as f64);
                    let spinsin = (s * size as f64) as f32;
                    let spincos = (c * size as f64) as f32;
                    let m = stretch * spincos;
                    (side.scale(m) + upv.scale(-spinsin), side.scale(spinsin) + upv.scale(m))
                } else {
                    (side.scale(size * stretch), upv.scale(size))
                };
                put_quad(v3f, org, right, up);
            }
            PARTICLE_SPARK => {
                let vel = V4::load3(p.vel.as_ptr());
                let d = vel.dot(vel);
                let root = (d as f64).sqrt();
                let up = vel.scale(if d != 0.0 { (1.0 / root) as f32 } else { d });
                let mut lenfactor = (p.stretch as f64 * 0.04 * (root as f32) as f64) as f32;
                if (lenfactor as f64) < size as f64 * 0.5 {
                    lenfactor = (size as f64 * 0.5) as f32;
                }
                put_beam(v3f, view, org + up.scale(-lenfactor), org + up.scale(lenfactor), size);
            }
            PARTICLE_VBEAM | PARTICLE_HBEAM => {
                let end = V4::load(p.vel.as_ptr());
                put_beam(v3f, view, org, end, size);
                let up = normalize(end - org);
                let v0 = org.dot(up) * (1.0 / 64.0) * p.stretch;
                let v1 = end.dot(up) * (1.0 / 64.0) * p.stretch;
                let [s1, t1, s2, t2] = (*v.textures.add(p.texnum as usize)).st;
                *(t2f as *mut [f32; 8]) = if p.orientation == PARTICLE_VBEAM { [s2, v0, s1, v0, s1, v1, s2, v1] } else { [v0, t1, v0, t2, v1, t2, v1, t1] };
            }
            _ => {}
        }
        if p.orientation <= PARTICLE_ORIENTED_DOUBLESIDED {
            // s1 t2, s1 t1, s2 t1, s2 t2
            st.shuffle::<0b01_00_11_00>().store(t2f);
            st.shuffle::<0b11_10_01_10>().store(t2f.add(4));
        }
        if let Some(edge) = v.edge {
            for k in 0..4 {
                edge(v3f.add(k * 3), v3f.add((k + 1) % 4 * 3));
            }
        }
    }
    *v.batches.add(batches) = list.len() as c_int;
    *v.num_batches = batches as c_int;
}
