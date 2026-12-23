// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Which sides of a light's shadowmap (a cube, one bit per side: +x -x +y -y +z -z) something touches, and the
//! triangle lists per side of a compiled light.
//!
//! A cube side is bounded by 4 of the 6 planes x = y, x = -y, y = z, y = -z, z = x and z = -x. Something entirely on
//! one side of such a plane misses 2 of the 4 cube sides that meet there. The tests for the plane pairs xy, yz and zx
//! are done at once here, one per lane.

use super::simd::{cross, dot as dot4, V4};
use super::*;
use crate::sys::{entity_render_t, msurface_t};

/// `MISSES[plane][sign bits of the 3 lanes]`: the cube sides something misses. Planes: in front of the plane sum,
/// behind it, in front of the difference, behind it.
const MISSES: [[u8; 8]; 4] = {
    // for the pair (0, 1), rotated by the lane
    let pairs: [u8; 4] = [2 | 2 << 2, 1 | 1 << 2, 2 | 1 << 2, 1 | 2 << 2];
    let mut t = [[0u8; 8]; 4];
    let mut plane = 0;
    while plane < 4 {
        let mut bits = 0;
        while bits < 8 {
            let mut lane = 0;
            while lane < 3 {
                if bits >> lane & 1 != 0 {
                    // sides 0..6 rotated left by 2 per lane
                    let m = (pairs[plane] as u32) << (2 * lane);
                    t[plane][bits] |= (m & 0x3f | m >> 6) as u8;
                }
                lane += 1;
            }
            bits += 1;
        }
        plane += 1;
    }
    t
};

/// The sides touched by points given as sums and differences of their coordinates (x and y, y and z, z and x).
/// `bias` widens the sides by the shadowmap border, `radius` is the size of the points.
#[inline(always)]
fn side_mask<const N: usize>(sum: [V4; N], dif: [V4; N], bias: V4, radius: Option<V4>) -> u32 {
    let far = |a: V4, b: V4| {
        let t = bias * b;
        (match radius {
            Some(r) => t + r,
            None => t,
        })
        .lt(a)
    };
    let zero = V4::splat(0.0);
    // sides are only missed if all points are clearly off the plane and on the same side of it
    let (mut fars, mut fard) = (0xf, 0xf);
    let (mut negs, mut negd, mut poss, mut posd) = (0xf, 0xf, 0xf, 0xf);
    for i in 0..N {
        let (a, b) = (sum[i].abs(), dif[i].abs());
        fars &= far(a, b).bits();
        fard &= far(b, a).bits();
        let (s, d) = (zero.le(sum[i]).bits(), zero.le(dif[i]).bits());
        poss &= s;
        negs &= !s;
        posd &= d;
        negd &= !d;
    }
    let t = |plane: usize, bits: u32| MISSES[plane][(bits & 7) as usize] as u32;
    0x3f & !(t(0, fars & poss) | t(1, fars & negs) | t(2, fard & posd) | t(3, fard & negd))
}

/// a matrix by columns, for whole-vector transforms with the C's order of operations
#[derive(Clone, Copy)]
struct Columns([V4; 4]);

impl Columns {
    #[inline(always)]
    fn new(m: &Matrix4x4) -> Columns {
        Columns(core::array::from_fn(|c| V4::new([m.m[0][c], m.m[1][c], m.m[2][c], 0.0])))
    }
    /// `Matrix4x4_Transform3x3`
    #[inline(always)]
    fn rotate(&self, v: V4) -> V4 {
        let v = v.array();
        V4::splat(v[0]) * self.0[0] + V4::splat(v[1]) * self.0[1] + V4::splat(v[2]) * self.0[2]
    }
    /// `Matrix4x4_Transform`
    #[inline(always)]
    fn transform(&self, v: V4) -> V4 {
        self.rotate(v) + self.0[3]
    }
}

/// R_Shadow_CalcTriangleSideMask: the sides a triangle touches, in light space.
#[inline(always)]
fn triangle_mask(p: [V4; 3], bias: V4) -> u32 {
    side_mask([p[0] + p[0].yzx(), p[1] + p[1].yzx(), p[2] + p[2].yzx()], [p[0] - p[0].yzx(), p[1] - p[1].yzx(), p[2] - p[2].yzx()], bias, None)
}

/// R_Shadow_CalcTriangleSideMask
///
/// # Safety
/// 3 floats each.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_trianglesides(p1: *const f32, p2: *const f32, p3: *const f32, bias: f32) -> i32 {
    triangle_mask([V4::load3(p1), V4::load3(p2), V4::load3(p3)], V4::splat(bias)) as i32
}

/// R_Shadow_CalcSphereSideMask: the sides a sphere touches, in light space.
///
/// # Safety
/// `p` 3 floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_spheresides(p: *const f32, radius: f32, bias: f32) -> i32 {
    let p = V4::load3(p);
    side_mask([p + p.yzx()], [p - p.yzx()], V4::splat(bias), Some(V4::splat(radius))) as i32
}

/// A light's transform for boxes.
struct BoxSides {
    center: Columns,
    radius: Columns,
    bias: V4,
}

impl BoxSides {
    fn new(worldtolight: &Matrix4x4, bias: f32) -> BoxSides {
        // Matrix4x4_Abs: turns a box's half size into the half size of its bounds in light space
        let abs = Matrix4x4 { m: worldtolight.m.map(|r| r.map(f32::abs)) };
        BoxSides { center: Columns::new(worldtolight), radius: Columns::new(&abs), bias: V4::splat(bias) }
    }

    /// R_Shadow_CalcBBoxSideMask
    #[inline(always)]
    unsafe fn mask(&self, mins: *const f32, maxs: *const f32) -> u32 {
        let (mins, maxs) = (V4::load3(mins), V4::load3(maxs));
        let radius = (maxs - mins) * V4::splat(0.5);
        let center = self.center.transform(mins + radius);
        let radius = self.radius.rotate(radius);
        let (lo, hi) = (center - radius, center + radius);
        // the corners furthest to both sides of each plane
        side_mask([hi + hi.yzx(), lo + lo.yzx()], [hi - lo.yzx(), lo - hi.yzx()], self.bias, None)
    }
}

/// R_Shadow_CalcBBoxSideMask for a list of world surfaces: a byte each in `sides`; returns all of them combined.
///
/// # Safety
/// `list` has `num` indexes into `surfaces`, `sides` room for `num` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_surfacesides(surfaces: *const msurface_t, list: *const i32, num: i32, sides: *mut u8, worldtolight: *const Matrix4x4, bias: f32) -> i32 {
    let b = BoxSides::new(&*worldtolight, bias);
    let mut all = 0;
    for i in 0..num.max(0) as usize {
        let s = surfaces.offset(*list.add(i) as isize);
        let m = b.mask((*s).mins.as_ptr(), (*s).maxs.as_ptr());
        *sides.add(i) = m as u8;
        all |= m;
    }
    all as i32
}

/// R_Shadow_CalcEntitySideMask for a list of entities, combined with `mask`. With `sides`, a byte is written for each
/// entity, without it stops as soon as all sides are touched.
///
/// # Safety
/// `entities` has `num` valid entities, `sides` null or room for `num` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_entitysides(entities: *const *mut entity_render_t, num: i32, sides: *mut u8, mask: i32, worldtolight: *const Matrix4x4, bias: f32) -> i32 {
    if num <= 0 {
        return mask;
    }
    let b = BoxSides::new(&*worldtolight, bias);
    let mut all = mask;
    for i in 0..num as usize {
        if sides.is_null() && all >= 0x3f {
            break;
        }
        let e = *entities.add(i);
        let m = b.mask((*e).mins.as_ptr(), (*e).maxs.as_ptr());
        if !sides.is_null() {
            *sides.add(i) = m as u8;
        }
        all |= m as i32;
    }
    all
}

/// R_Shadow_CullFrustumSides: the sides whose cone the view frustum touches.
///
/// # Safety
/// Both valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_frustumsides(light: *const rtlight_t, view: *const View, size: f32, border: f32, nearclip: f64, farclip: f64) -> i32 {
    let view = &*view;
    // SAFETY: matrix4x4_t is 16 floats
    let tolight = &*(&raw const (*light).matrix_worldtolight as *const Matrix4x4);
    let toworld = &(*light).matrix_lighttoworld.m;
    let o = [toworld[0][3], toworld[1][3], toworld[2][3]];
    let scale = (size - 2.0 * border) / size;
    let scale = 2.0 / (scale * scale + 2.0);
    let bias = border / (size - border);
    let mut sides = 0x3f;

    // the cones around the sides against the frustum planes: a plane behind the light that a cone faces away from
    let mut plane = |p: &Plane, sign: bool| {
        let n = transform3x3(tolight, &p.normal);
        let len = scale * dot(&n, &n);
        for a in 0..3 {
            if n[a] * n[a] > len {
                let toward = if sign { n[a] >= 0.0 } else { n[a] < 0.0 };
                sides &= !((if toward { 1 } else { 2 }) << (2 * a));
            }
        }
    };
    for p in &view.frustum[..5] {
        if !(p.diff(&o) as f64 > -0.03125) {
            plane(p, false);
        }
    }
    // the far plane is as the near plane, facing the other way
    if view.frustum[4].diff(&o) as f64 >= farclip - nearclip + 0.03125 {
        plane(&view.frustum[4], true);
    }

    // This usually clips more, but sometimes others: the view origin and the directions to the frustum's corners (as
    // if endless) against the planes between the sides
    // SAFETY: arrays of 3 floats
    let at = |v: &Vec3| V4::load3(v.as_ptr());
    let c = Columns::new(tolight);
    let p = c.transform(at(&view.origin));
    let (sum, dif) = (p + p.yzx(), p - p.yzx());
    let zero = V4::splat(0.0);
    let (a, b, bias) = (sum.abs(), dif.abs(), V4::splat(bias));
    // per plane: something is in front of it, or behind
    let (near_s, near_d) = (a.le(bias * b).bits(), b.le(bias * a).bits());
    let (s, d) = (zero.le(sum).bits(), zero.le(dif).bits());
    let (mut poss, mut negs) = (near_s | s, near_s | !s);
    let (mut posd, mut negd) = (near_d | d, near_d | !d);
    for corner in &view.frustumcorner {
        let n = c.transform(at(corner)) - p;
        let (sum, dif) = (n + n.yzx(), n - n.yzx());
        poss |= zero.lt(sum).bits();
        negs |= sum.lt(zero).bits();
        posd |= zero.lt(dif).bits();
        negd |= dif.lt(zero).bits();
    }
    // the sides behind a plane are missed if nothing is behind it
    let t = |plane: usize, bits: u32| MISSES[plane][(bits & 7) as usize] as i32;
    sides & !(t(0, !negs) | t(1, !poss) | t(2, !negd) | t(3, !posd))
}

/// What R_Shadow_ChooseSidesFromBox reads and writes (`xrs_choosesides_t`).
#[repr(C)]
pub struct ChooseSides {
    pub vertex3f: *const f32,
    pub element3i: *const i32,
    pub worldtolight: *const Matrix4x4,
    /// the light, for a point light (`direction` null)
    pub origin: *const f32,
    /// the direction of the light, for a directional light
    pub direction: *const f32,
    pub lightmins: *const Vec3,
    pub lightmaxs: *const Vec3,
    pub surfacemins: *const Vec3,
    pub surfacemaxs: *const Vec3,
    /// triangles per side, null to only find the sides touched
    pub totals: *mut [i32; 6],
    /// the triangles found with their sides, room for all of the model's
    pub sides: *mut u8,
    pub sideslist: *mut i32,
    pub numsides: *mut i32,
    pub firsttriangle: i32,
    pub numtriangles: i32,
    /// 1: triangles facing the light cast shadows, 0: those facing away, else none
    pub frontside: i32,
    pub bias: f32,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<ChooseSides>() == 120 && core::mem::offset_of!(ChooseSides, firsttriangle) == 104);

/// R_Shadow_ChooseSidesFromBox: finds the triangles of a surface that cast shadows from a light, and the shadowmap
/// sides each touches. Returns all sides combined.
///
/// # Safety
/// `c` valid with everything it points to, nothing written to is aliased.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_choosesides(c: *const ChooseSides) -> i32 {
    let c = &*c;
    let (lmins, lmaxs, smins, smaxs) = (&*c.lightmins, &*c.lightmaxs, &*c.surfacemins, &*c.surfacemaxs);
    if !overlap(lmins, lmaxs, smins, smaxs) {
        return 0;
    }
    // triangles are only tested against the light's box if the surface isn't entirely inside it
    let inside = (0..3).all(|i| smins[i] >= lmins[i] && smaxs[i] <= lmaxs[i]);
    match (c.direction.is_null(), inside) {
        (true, true) => choose::<false, false>(c),
        (true, false) => choose::<false, true>(c),
        (false, true) => choose::<true, false>(c),
        (false, false) => choose::<true, true>(c),
    }
}

unsafe fn choose<const DIRECTIONAL: bool, const CULL: bool>(c: &ChooseSides) -> i32 {
    let front = match c.frontside {
        0 => false,
        1 => true,
        _ => return 0,
    };
    let m = Columns::new(&*c.worldtolight);
    let bias = V4::splat(c.bias);
    let from = V4::load3(if DIRECTIONAL { c.direction } else { c.origin });
    let (lmins, lmaxs) = (V4::load3(c.lightmins as *const f32), V4::load3(c.lightmaxs as *const f32));
    let mut all = 0;
    let mut n = if c.totals.is_null() { 0 } else { *c.numsides };
    let mut totals = [0i32; 6];
    for t in c.firsttriangle..c.firsttriangle.wrapping_add(c.numtriangles) {
        let e = c.element3i.offset(t as isize * 3);
        let v = |k: usize| V4::load3(c.vertex3f.offset(*e.add(k) as isize * 3));
        let v = [v(0), v(1), v(2)];
        // TriangleNormal
        let normal = cross(v[0] - v[1], v[2] - v[1]);
        let facing = if DIRECTIONAL { dot4(normal, from) < 0.0 } else { dot4(from - v[0], normal) > 0.0 };
        if facing != front {
            continue;
        }
        if CULL {
            // TriangleBBoxOverlapsBox
            let (lo, hi) = (v[0].min(v[1].min(v[2])), v[0].max(v[1].max(v[2])));
            if lo.lt(lmaxs).and(lmins.lt(hi)).bits() & 7 != 7 {
                continue;
            }
        }
        let mask = triangle_mask(v.map(|v| m.transform(v)), bias);
        all |= mask;
        if !c.totals.is_null() {
            for (side, t) in totals.iter_mut().enumerate() {
                *t += (mask >> side & 1) as i32;
            }
            *c.sides.add(n as usize) = mask as u8;
            *c.sideslist.add(n as usize) = t;
            n += 1;
        }
    }
    if !c.totals.is_null() {
        for (out, t) in (*c.totals).iter_mut().zip(totals) {
            *out += t;
        }
        *c.numsides = n;
    }
    all as i32
}

/// The index lists of R_Shadow_ShadowMapFromList: copies the triangles found by `xrs_shadow_choosesides` into one
/// list per side, one after the other in `out`, and sets where each starts. Returns the number of triangles.
///
/// # Safety
/// `sides` and `list` have `num` entries (`list` indexes triangles of `elements`), `totals` counts the bits of
/// `sides`, `out` has room for that many triangles, `offsets` 6 ints. Nothing written to is aliased.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_sidelists(elements: *const [i32; 3], num: i32, totals: *const [i32; 6], sides: *const u8, list: *const i32, out: *mut [i32; 3], offsets: *mut [i32; 6]) -> i32 {
    let mut count = 0i32;
    let mut to = [core::ptr::null_mut(); 6];
    for i in 0..6 {
        to[i] = out.offset(count as isize);
        (*offsets)[i] = count;
        count += (*totals)[i];
    }
    for i in 0..num.max(0) as usize {
        let e = *elements.offset(*list.add(i) as isize);
        let mut mask = *sides.add(i) as u32 & 0x3f;
        while mask != 0 {
            let p = &mut to[mask.trailing_zeros() as usize];
            **p = e;
            *p = p.add(1);
            mask &= mask - 1;
        }
    }
    count
}
