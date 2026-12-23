// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! deformvertexes of q3 shaders: sprite flares and things in maps, water waves, bulges and other deformations.
//! They change the copied vertices of a batch in place.

use super::simd::{cross, dot, normalize, sub};
use super::state::*;
use super::wave;
use crate::matrix::Matrix4x4;
use crate::meshbuild::normals::{xrs_mod_buildnormals, xrs_mod_buildtexturevectorsfromnormals};
use crate::meshbuild::simd::F4;
use crate::sys::q3shaderinfo_deform_t;
use core::ffi::c_int;
use core::ptr::addr_of;

pub const AUTOSPRITE: c_int = 2;
pub const AUTOSPRITE2: c_int = 3;
pub const BULGE: c_int = 12;
pub const WAVE: c_int = 13;
pub const NORMAL: c_int = 14;
pub const MOVE: c_int = 15;

/// The texture's deforms up to the first that is none, with their type as a number (a shader could in theory have
/// one that isn't in the enum).
#[inline(always)]
pub unsafe fn deforms(rs: &RSurface, env: &Env, index: usize) -> Option<(c_int, *const q3shaderinfo_deform_t)> {
    if index >= 4 {
        return None;
    }
    let d = (addr_of!((*rs.texture).deforms) as *const q3shaderinfo_deform_t).add(index);
    let kind = *(addr_of!((*d).deform) as *const c_int);
    (kind != 0 && *env.deformvertexes != 0).then_some((kind, d))
}

/// Matrix4x4_Transform3x3 and VectorNormalize
#[inline(always)]
fn view_direction(m: &Matrix4x4, v: &[f32; 3]) -> [f32; 3] {
    normalize(&core::array::from_fn(|r| dot(v, &[m.m[r][0], m.m[r][1], m.m[r][2]])))
}

/// the copied batch, which starts at vertex and triangle 0
struct Batch<'a> {
    rs: &'a mut RSurface,
    env: &'a Env,
    vertices: usize,
    triangles: usize,
}

impl Batch<'_> {
    unsafe fn build_normals(&mut self) {
        let b = &self.rs.batch;
        // the C would crash writing normals that weren't asked for
        if !b.normal3f.data.is_null() {
            xrs_mod_buildnormals(0, self.vertices as c_int, self.triangles as c_int, b.vertex3f.data, b.element3i.data, b.normal3f.data, *self.env.areaweighting != 0);
        }
    }
    unsafe fn build_vectors(&mut self) {
        let b = &self.rs.batch;
        if !b.normal3f.data.is_null() {
            xrs_mod_buildtexturevectorsfromnormals(
                0, self.vertices as c_int, self.triangles as c_int, b.vertex3f.data, b.texcoordtexture2f.data, b.normal3f.data, b.element3i.data,
                b.svector3f.data, b.tvector3f.data, *self.env.areaweighting != 0,
            );
        }
    }
    #[inline(always)]
    unsafe fn vertex(&self, j: usize) -> *mut [f32; 3] {
        self.rs.batch.vertex3f.data.add(j * 3) as *mut [f32; 3]
    }
    #[inline(always)]
    unsafe fn normal(&self, j: usize) -> *mut [f32; 3] {
        self.rs.batch.normal3f.data.add(j * 3) as *mut [f32; 3]
    }
    /// moves the vertex along its normal
    #[inline(always)]
    unsafe fn push(&self, j: usize, distance: f32) {
        let (v, n) = (&mut *self.vertex(j), &*self.normal(j));
        for k in 0..3 {
            v[k] += distance * n[k];
        }
    }
    #[inline(always)]
    unsafe fn center(&self, j: usize) -> [f32; 3] {
        let mut center = [0.0f32; 3];
        for i in 0..4 {
            for (c, v) in center.iter_mut().zip(*self.vertex(j + i)) {
                *c += v;
            }
        }
        center.map(|c| c * 0.25)
    }

    /// turns each quad to face the view
    unsafe fn autosprite(&mut self) {
        let m = &self.rs.inversematrix;
        let newforward = view_direction(m, &*self.env.view_forward);
        let newright = view_direction(m, &*self.env.view_right);
        let newup = view_direction(m, &*self.env.view_up);
        if self.vertices == 0 {
            return;
        }
        let (svector, tvector) = (self.rs.batch.svector3f.data as *const [f32; 3], self.rs.batch.tvector3f.data as *const [f32; 3]);
        // sometimes we're on a renderpath that does not use vectors (GL11/GL13/GLES1)
        if dot(&*self.normal(0), &*self.normal(0)) == 0.0 {
            self.build_normals();
        }
        if dot(&*svector, &*svector) == 0.0 {
            self.build_vectors();
        }
        let splat3 = |v: &[f32; 3]| [F4::splat(v[0]), F4::splat(v[1]), F4::splat(v[2])];
        let (toforward, toright, toup) = (splat3(&newforward), splat3(&newright), splat3(&newup));
        // a single autosprite surface can contain multiple sprites...
        for j in (0..self.vertices.saturating_sub(3)).step_by(4) {
            let center = splat3(&self.center(j));
            let v = crate::meshbuild::simd::sub(F4::load3(self.vertex(j) as *const f32), center);
            let along = |axis: *const [f32; 3]| crate::meshbuild::simd::dot(splat3(&*axis), v);
            let (forward, right, up) = (along(self.normal(j)), along(svector.add(j)), along(tvector.add(j)));
            let at = |k: usize| center[k].add(forward.mul(toforward[k])).add(right.mul(toright[k])).add(up.mul(toup[k]));
            F4::store3([at(0), at(1), at(2)], self.vertex(j) as *mut f32);
        }
        // if we get here, NEED_NORMAL and NEED_VECTOR are in batchneed, so no need to check
        self.build_normals();
        self.build_vectors();
    }

    /// turns each quad around its long axis to face the view
    unsafe fn autosprite2(&mut self, batchneed: c_int) {
        const EDGES: [[usize; 2]; 6] = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];
        for j in (0..self.vertices.saturating_sub(3)).step_by(4) {
            let quad: *mut [[f32; 3]; 4] = self.vertex(j) as *mut [[f32; 3]; 4];
            let center = self.center(j);
            let v = &mut *quad;
            // find the two shortest edges, then use them to define the
            // axis vectors for rotating around the central axis
            let mut shortest = [(0.0f32, EDGES[0]); 2];
            for (i, e) in EDGES.into_iter().enumerate() {
                let (v1, v2) = (&v[e[0]], &v[e[1]]);
                let d = sub(v1, v2);
                let mut l = dot(&d, &d);
                // this length bias tries to make sense of square polygons, assuming they are meant to be upright
                if v1[2] != v2[2] {
                    l += 1.0 / 1024.0;
                }
                if shortest[0].0 > l || i == 0 {
                    shortest[1] = shortest[0];
                    shortest[0] = (l, e);
                } else if shortest[1].0 > l || i == 1 {
                    shortest[1] = (l, e);
                }
            }
            let ends = |e: [usize; 2]| (v[e[0]], v[e[1]]);
            let halfway = |(a, b): ([f32; 3], [f32; 3])| -> [f32; 3] { core::array::from_fn(|k| a[k] + 0.5 * (b[k] - a[k])) };
            let (short, other) = (ends(shortest[0].1), ends(shortest[1].1));
            let (start, end) = (halfway(short), halfway(other));
            // this calculates the right vector from the shortest edge
            // and the up vector from the edge midpoints
            let right = normalize(&sub(&short.0, &short.1));
            let up = normalize(&sub(&end, &start));
            // calculate a forward vector to use instead of the original plane normal (this is how we get a new right vector)
            let forward = sub(&self.rs.localvieworigin, &center).map(|f| -f);
            // VectorReflect with 0: the part along up is taken out (in double)
            let d = -(dot(&forward, &up) as f64);
            let forward: [f32; 3] = core::array::from_fn(|k| (forward[k] as f64 + d * up[k] as f64) as f32);
            let newright = normalize(&cross(&up, &normalize(&forward)));
            // rotate the quad around the up axis vector, this is made
            // especially easy by the fact we know the quad is flat,
            // so we only have to subtract the center position and
            // measure distance along the right vector, and then
            // multiply that by the newright vector and add back the
            // center position
            // we also need to subtract the old position to undo the
            // displacement from the center, which we do with a
            // DotProduct, the subtraction/addition of center is also
            // optimized into DotProducts here
            let l = dot(&right, &center);
            for v in v.iter_mut() {
                let f = dot(&right, v) - l;
                for k in 0..3 {
                    v[k] = v[k] + -f * right[k] + f * newright[k];
                }
            }
        }
        if batchneed & (NEED_NORMAL | NEED_VECTOR) != 0 {
            self.build_normals();
        }
        if batchneed & NEED_VECTOR != 0 {
            self.build_vectors();
        }
    }

    /// deform the normals to make reflections wavey
    unsafe fn wavy_normals(&mut self, batchneed: c_int, d: &q3shaderinfo_deform_t) {
        // (the C puts the normals in new memory here, though they are a copy already)
        let time = (self.rs.shadertime * d.parms[1] as f64) as f32;
        for j in 0..self.vertices {
            let v = (*self.vertex(j)).map(|x| x * 0.98);
            let noise = wave::noise4f_xyz(self.env, v[0], v[1], v[2], time);
            let normal = &mut *self.normal(j);
            *normal = normalize(&core::array::from_fn(|k| normal[k] + d.parms[0] * noise[k]));
        }
        if batchneed & NEED_VECTOR != 0 {
            self.build_vectors();
        }
    }

    /// deform vertex array to make wavey water and flags and such
    unsafe fn wave(&mut self, batchneed: c_int, d: &q3shaderinfo_deform_t) {
        if !wave::test(self.rs, d.wavefunc, &d.waveparms) {
            return;
        }
        let mut parms = d.waveparms;
        // this is how a divisor of vertex influence on deformation
        let animpos = if d.parms[0] != 0.0 { 1.0 / d.parms[0] } else { 100.0 };
        if parms[3] != 0.0 {
            // if the wavefunc depends on time, evaluate it per-vertex
            for j in 0..self.vertices {
                let v = &*self.vertex(j);
                parms[2] = d.waveparms[2] + (v[0] + v[1] + v[2]) * animpos;
                self.push(j, wave::evaluate(self.rs, d.wavefunc, &parms));
            }
        } else {
            let distance = wave::evaluate(self.rs, d.wavefunc, &parms);
            for j in 0..self.vertices {
                self.push(j, distance);
            }
        }
        self.rebuild(batchneed);
    }

    /// deform vertex array to make the surface have moving bulges
    unsafe fn bulge(&mut self, batchneed: c_int, d: &q3shaderinfo_deform_t) {
        let time = self.rs.shadertime * d.parms[2] as f64;
        for j in 0..self.vertices {
            let s = *self.rs.batch.texcoordtexture2f.data.add(j * 2);
            self.push(j, (((s * d.parms[0]) as f64 + time).sin() * d.parms[1] as f64) as f32);
        }
        self.rebuild(batchneed);
    }

    unsafe fn rebuild(&mut self, batchneed: c_int) {
        // if we get here, NEED_NORMAL is in batchneed, so no need to check
        self.build_normals();
        if batchneed & NEED_VECTOR != 0 {
            self.build_vectors();
        }
    }

    unsafe fn move_all(&mut self, d: &q3shaderinfo_deform_t) {
        if !wave::test(self.rs, d.wavefunc, &d.waveparms) {
            return;
        }
        let scale = wave::evaluate(self.rs, d.wavefunc, &d.waveparms);
        let by = d.parms.map(|p| p * scale);
        for v in core::slice::from_raw_parts_mut(self.vertex(0), self.vertices) {
            for k in 0..3 {
                v[k] += by[k];
            }
        }
    }
}

/// Applies the texture's deforms to the copied vertices.
///
/// # Safety
/// The batch was copied, with all arrays that its deforms need.
pub unsafe fn apply(rs: &mut RSurface, env: &Env, batchneed: c_int, vertices: usize, triangles: usize) {
    let mut b = Batch { rs, env, vertices, triangles };
    let mut index = 0;
    while let Some((kind, d)) = deforms(b.rs, env, index) {
        index += 1;
        match kind {
            AUTOSPRITE => b.autosprite(),
            AUTOSPRITE2 => b.autosprite2(batchneed),
            NORMAL => b.wavy_normals(batchneed, &*d),
            WAVE => b.wave(batchneed, &*d),
            BULGE => b.bulge(batchneed, &*d),
            MOVE => b.move_all(&*d),
            // projectionShadow and text do nothing
            _ => {}
        }
    }
}
