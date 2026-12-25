// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c, engine/gl_rmain.c, engine/gl_backend.c and engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The CPU maths of realtime lights and view culling (replaces most of the non-GL code of engine/r_shadow.c, and
//! R_View_SetFrustum, R_View_UpdateEntityVisible and R_CanSeeBox of gl_rmain.c, R_ScissorForBBox of gl_backend.c,
//! Mod_AllocLightmap_Reset/Block of model_shared.c).
//!
//! - `view`: frustum planes and corners, the planes that enclose a light and the frustum, scissor rectangles
//! - `visible`: which entities the view and a light touch, visibility by random traces
//! - `sides`: which of the 6 shadowmap sides triangles, boxes and entities touch, and the index lists per side
//! - `atlas`: rectangle packing, shadowmap sizes and the layout of the shadowmap atlas
//! - `prepare`: the lights of a frame, and what each lights and shadows
//! - `draw`: drawing the shadow maps and the light of each of them
//! - `corona`: which coronas show, and their color
//! - `lights`: filling in a light, and compiling the ones that don't move
//! - `lightfile`: .rtlights, .lights and light entities
//! - `model`: the orthographic view and box of r_shadows 2
//! - `bouncegrid`: the particle traced light grid
//!
//! Exact: the same float math in the same order, the same rand() calls, the same callbacks in the same order.
//! R_CullFrustum and R_CullBox stay in C for the C callers (gcc inlines them there); `cull_box` is the same test for
//! the loops here.

use crate::matrix::Matrix4x4;
use crate::sys::{memexpandablearray_t, rtlight_t};

pub(crate) mod atlas;
mod bouncegrid;
mod corona;
mod draw;
mod lightfile;
mod lights;
mod model;
mod prepare;
mod sides;
mod simd;
mod view;
mod visible;

pub use atlas::*;
pub use bouncegrid::*;
pub use corona::*;
pub use draw::*;
pub use lightfile::*;
pub use lights::*;
pub use model::*;
pub use prepare::*;
pub use sides::*;
pub use view::*;
pub use visible::*;

/// `vec3_t`
pub(crate) type Vec3 = [f32; 3];

/// `mplane_t`
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Plane {
    pub normal: Vec3,
    pub dist: f32,
    /// 0 to 2: the normal is exactly that axis
    pub axis: i32,
    /// bit per negative component of the normal
    pub signbits: i32,
}

impl Plane {
    /// `PlaneClassify`
    pub(crate) fn classify(&mut self) {
        let n = &self.normal;
        self.axis = n.iter().position(|&c| c == 1.0).unwrap_or(3) as i32;
        self.signbits = (n[0] < 0.0) as i32 | ((n[1] < 0.0) as i32) << 1 | ((n[2] < 0.0) as i32) << 2;
    }

    /// `PlaneDiff`: how far `p` is in front
    #[inline]
    pub(crate) fn diff(&self, p: &Vec3) -> f32 {
        (if self.axis < 3 { p[(self.axis & 3) as usize] } else { dot(p, &self.normal) }) - self.dist
    }
}

/// `r_viewport_t`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Viewport {
    pub cameramatrix: Matrix4x4,
    pub viewmatrix: Matrix4x4,
    pub projectmatrix: Matrix4x4,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub width: i32,
    pub height: i32,
    pub depth: i32,
    pub kind: i32,
    pub screentodepth: [f32; 2],
}

/// the first part of `r_refdef_view_t`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct View {
    pub matrix: Matrix4x4,
    pub inverse_matrix: Matrix4x4,
    pub origin: Vec3,
    pub forward: Vec3,
    pub left: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub numfrustumplanes: i32,
    pub frustum: [Plane; 6],
    pub useclipplane: bool,
    pub usecustompvs: bool,
    pub clipplane: Plane,
    pub frustum_x: f32,
    pub frustum_y: f32,
    pub frustumcorner: [Vec3; 4],
    pub useperspective: i32,
    pub usevieworiginculling: i32,
    pub ortho_x: f32,
    pub ortho_y: f32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub width: i32,
    pub height: i32,
    pub depth: i32,
    pub viewport: Viewport,
}

// engine/gl_rmain.c and engine/r_shadow.c assert the same numbers
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(size_of::<Plane>() == 24 && offset_of!(Plane, signbits) == 20);
    assert!(size_of::<Viewport>() == 228 && offset_of!(Viewport, x) == 192);
    assert!(offset_of!(View, origin) == 128 && offset_of!(View, numfrustumplanes) == 188 && offset_of!(View, frustum) == 192);
    assert!(offset_of!(View, clipplane) == 340 && offset_of!(View, frustumcorner) == 372 && offset_of!(View, useperspective) == 420);
    assert!(offset_of!(View, viewport) == 460);
};

/// `min(a, b)`: b if either is NaN
#[inline(always)]
fn min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

/// `max(a, b)`: b if either is NaN
#[inline(always)]
fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

/// `bound(lo, v, hi)`: lo if v is NaN
#[inline(always)]
fn bound<T: PartialOrd>(lo: T, v: T, hi: T) -> T {
    if v >= lo {
        if v < hi {
            v
        } else {
            hi
        }
    } else {
        lo
    }
}

/// `DotProduct`
#[inline(always)]
pub(crate) fn dot(a: &Vec3, b: &Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `CrossProduct`
#[inline(always)]
pub(crate) fn cross(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[inline(always)]
fn add(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline(always)]
pub(crate) fn sub(a: &Vec3, b: &Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `VectorScale`
#[inline(always)]
pub(crate) fn scale(a: &Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `VectorMA`: a + s * b
#[inline(always)]
pub(crate) fn ma(a: &Vec3, s: f32, b: &Vec3) -> Vec3 {
    [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]]
}

/// `VectorMA` with a double scale: the sum is rounded once
#[inline(always)]
pub(crate) fn ma64(a: &Vec3, s: f64, b: &Vec3) -> Vec3 {
    let f = |i: usize| (a[i] as f64 + s * b[i] as f64) as f32;
    [f(0), f(1), f(2)]
}

/// `VectorNormalize`: the length is rounded to float, the reciprocal is computed in double
#[inline(always)]
pub(crate) fn normalize(v: &Vec3) -> Vec3 {
    let mut il = dot(v, v);
    if il != 0.0 {
        il = (1.0 / (il as f64).sqrt()) as f32;
    }
    scale(v, il)
}

/// `VectorLength`, still in double
#[inline(always)]
pub(crate) fn length(v: &Vec3) -> f64 {
    (dot(v, v) as f64).sqrt()
}

/// `TriangleNormal`
#[inline(always)]
fn triangle_normal(a: &Vec3, b: &Vec3, c: &Vec3) -> Vec3 {
    cross(&sub(a, b), &sub(c, b))
}

/// `Matrix4x4_Transform3x3`
#[inline(always)]
fn transform3x3(m: &Matrix4x4, v: &Vec3) -> Vec3 {
    let f = |r: &[f32; 4]| v[0] * r[0] + v[1] * r[1] + v[2] * r[2];
    [f(&m.m[0]), f(&m.m[1]), f(&m.m[2])]
}

/// `BoxesOverlap`
#[inline(always)]
fn overlap(amins: &Vec3, amaxs: &Vec3, bmins: &Vec3, bmaxs: &Vec3) -> bool {
    (0..3).all(|i| amins[i] <= bmaxs[i] && amaxs[i] >= bmins[i])
}

/// `_R_CullBox`: true if the box is entirely behind one of the planes, not counting plane `ignore`
/// (`FRUSTUM_NEAR` as R_CullFrustum, which skips the near clip plane, -1 as R_CullBox)
#[inline(always)]
fn cull_box(mins: &Vec3, maxs: &Vec3, planes: &[Plane], ignore: i32) -> bool {
    planes.iter().enumerate().any(|(i, p)| {
        let c = |a: usize| if p.signbits & 1 << a != 0 { mins[a] } else { maxs[a] };
        i as i32 != ignore && p.normal[0] * c(0) + p.normal[1] * c(1) + p.normal[2] * c(2) < p.dist
    })
}
const FRUSTUM_NEAR: i32 = 4;

impl View {
    /// the planes in use
    #[inline]
    fn planes(&self) -> &[Plane] {
        &self.frustum[..self.numfrustumplanes.clamp(0, 6) as usize]
    }
}

/// The planes a light's shadow casters are culled with.
#[inline]
fn light_planes(l: &rtlight_t) -> &[Plane] {
    let n = l.cached_numfrustumplanes.clamp(0, 5) as usize;
    // SAFETY: mplane_t and Plane have the same layout (asserted on both sides)
    unsafe { core::slice::from_raw_parts(l.cached_frustumplanes.as_ptr() as *const Plane, n) }
}

/// `Mem_ExpandableArray_RecordAtIndex` for every record in use, with its index
pub(crate) unsafe fn records<T>(l: &memexpandablearray_t) -> impl Iterator<Item = (usize, *mut T)> + '_ {
    let per = l.numrecordsperarray;
    (0..l.numarrays).flat_map(move |i| {
        let a = &*l.arrays.add(i);
        // the C stops after the last record in use
        let mut left = a.numflaggedrecords;
        (0..per).map_while(move |j| {
            if left == 0 {
                return None;
            }
            if *a.allocflags.add(j) == 0 {
                return Some(None);
            }
            left -= 1;
            Some(Some((i * per + j, a.data.add(j * l.recordsize) as *mut T)))
        })
    })
    .flatten()
}

/// `Mem_ExpandableArray_RecordAtIndex`
pub(crate) unsafe fn record<T>(l: &memexpandablearray_t, index: usize) -> Option<*mut T> {
    let (i, j) = (index / l.numrecordsperarray, index % l.numrecordsperarray);
    if i >= l.numarrays {
        return None;
    }
    let a = &*l.arrays.add(i);
    (*a.allocflags.add(j) != 0).then(|| a.data.add(j * l.recordsize) as *mut T)
}
