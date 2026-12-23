// Copyright (C) 2002-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/collision.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The two sweeps that player movement consists of, vectorised: an axis-aligned box against a brush of the map, and
//! against a triangle. Everything else goes to `brush_brush_scalar`, which follows the C line by line.
//!
//! The results are bit-identical to that scalar version, for these reasons:
//! - Float addition and multiplication are monotonic, so the smallest dot product over the 8 corners of a box is the
//!   sum of the smallest product on each axis. Only the sign of a zero can differ, so a zero is computed again the
//!   scalar way where its sign reaches the trace.
//! - A plane that separates the brushes ends the C's loop without a write to the trace, whichever plane it is. So
//!   that test may run first and in any order. All other steps depend on the order, and `resolve` keeps it.
//! - The second plane of a pair of crossed edges is the first one negated: its nearest and furthest points are the
//!   first one's furthest and nearest.
//! - This holds for finite numbers. `Mover::new` and the callers send anything huge or NaN to the scalar version.

use super::*;
use core::arch::x86_64::*;
use std::mem::MaybeUninit;

/// coordinates below this can't overflow in any product here
const LIMIT: f32 = 16777216.0;

/// more planes than this (never seen in a map) go to the scalar version
const MAXPLANES: usize = 64;

/// The brush that moves, prepared once for everything it is swept against.
pub(crate) struct Mover {
    ts: *const colbrushf_t,
    te: *const colbrushf_t,
    /// corners at the start and at the end (4th lane unused)
    slo: __m128,
    shi: __m128,
    elo: __m128,
    ehi: __m128,
    /// both are boxes from xrs_collision_brushforbox with sane coordinates: the vector code applies
    simple: bool,
}

/// what the planes, taken in the C's order, say about the sweep
struct Contact {
    /// the plane of the impact, if the sweep starts outside
    plane: Option<usize>,
    leavefrac: f32,
}

#[inline(always)]
fn xyz(v: __m128) -> [f32; 3] {
    let mut a = [0f32; 4];
    unsafe { _mm_storeu_ps(a.as_mut_ptr(), v) };
    [a[0], a[1], a[2]]
}

#[inline(always)]
unsafe fn load3(p: *const f32) -> __m128 {
    _mm_movelh_ps(_mm_castsi128_ps(_mm_loadl_epi64(p as *const __m128i)), _mm_load_ss(p.add(2)))
}

/// `snap` on each lane
#[inline(always)]
unsafe fn snap3(v: __m128) -> __m128 {
    let x = _mm_add_ps(_mm_mul_ps(v, _mm_set1_ps(32.0)), _mm_set1_ps(0.5));
    let t = _mm_cvtepi32_ps(_mm_cvttps_epi32(x));
    let down = _mm_sub_ps(t, _mm_and_ps(_mm_cmpgt_ps(t, x), _mm_set1_ps(1.0)));
    let small = _mm_cmplt_ps(_mm_andnot_ps(_mm_set1_ps(-0.0), x), _mm_set1_ps(8388608.0));
    let f = _mm_or_ps(_mm_and_ps(small, down), _mm_andnot_ps(small, x));
    _mm_mul_ps(f, _mm_set1_ps(1.0 / 32.0))
}

/// the C's `(float)(1.0f / sqrt(len2))` on each lane, 0 for 0
#[inline(always)]
unsafe fn inverse_length(len2: __m128) -> __m128 {
    let one = _mm_set1_pd(1.0);
    let lo = _mm_cvtpd_ps(_mm_div_pd(one, _mm_sqrt_pd(_mm_cvtps_pd(len2))));
    let hi = _mm_cvtpd_ps(_mm_div_pd(one, _mm_sqrt_pd(_mm_cvtps_pd(_mm_movehl_ps(len2, len2)))));
    _mm_and_ps(_mm_movelh_ps(lo, hi), _mm_cmpneq_ps(len2, _mm_setzero_ps()))
}

/// up to 4 vectors, one per lane
#[derive(Clone, Copy)]
struct Soa {
    x: __m128,
    y: __m128,
    z: __m128,
}

impl Soa {
    #[inline(always)]
    unsafe fn splat(v: __m128) -> Soa {
        Soa { x: _mm_shuffle_ps::<0b00_00_00_00>(v, v), y: _mm_shuffle_ps::<0b01_01_01_01>(v, v), z: _mm_shuffle_ps::<0b10_10_10_10>(v, v) }
    }
    /// DotProduct: (x*x + y*y) + z*z
    #[inline(always)]
    unsafe fn dot(self, b: Soa) -> __m128 {
        _mm_add_ps(_mm_add_ps(_mm_mul_ps(self.x, b.x), _mm_mul_ps(self.y, b.y)), _mm_mul_ps(self.z, b.z))
    }
    #[inline(always)]
    unsafe fn cross(self, b: Soa) -> Soa {
        Soa {
            x: _mm_sub_ps(_mm_mul_ps(self.y, b.z), _mm_mul_ps(self.z, b.y)),
            y: _mm_sub_ps(_mm_mul_ps(self.z, b.x), _mm_mul_ps(self.x, b.z)),
            z: _mm_sub_ps(_mm_mul_ps(self.x, b.y), _mm_mul_ps(self.y, b.x)),
        }
    }
    #[inline(always)]
    unsafe fn normalize(self) -> Soa {
        let il = inverse_length(self.dot(self));
        Soa { x: _mm_mul_ps(self.x, il), y: _mm_mul_ps(self.y, il), z: _mm_mul_ps(self.z, il) }
    }
    #[inline(always)]
    unsafe fn add(self, b: Soa) -> Soa {
        Soa { x: _mm_add_ps(self.x, b.x), y: _mm_add_ps(self.y, b.y), z: _mm_add_ps(self.z, b.z) }
    }
    #[inline(always)]
    unsafe fn lane(self, i: usize) -> [f32; 3] {
        let g = |v: __m128| {
            let mut a = [0f32; 4];
            _mm_storeu_ps(a.as_mut_ptr(), v);
            a[i]
        };
        [g(self.x), g(self.y), g(self.z)]
    }
}

/// nearest and furthest corner of the box lo..hi along each of the normals `n`
#[inline(always)]
unsafe fn box_range(lo: &Soa, hi: &Soa, n: &Soa) -> (__m128, __m128) {
    let (ax, bx) = (_mm_mul_ps(lo.x, n.x), _mm_mul_ps(hi.x, n.x));
    let (ay, by) = (_mm_mul_ps(lo.y, n.y), _mm_mul_ps(hi.y, n.y));
    let (az, bz) = (_mm_mul_ps(lo.z, n.z), _mm_mul_ps(hi.z, n.z));
    (
        _mm_add_ps(_mm_add_ps(_mm_min_ps(ax, bx), _mm_min_ps(ay, by)), _mm_min_ps(az, bz)),
        _mm_add_ps(_mm_add_ps(_mm_max_ps(ax, bx), _mm_max_ps(ay, by)), _mm_max_ps(az, bz)),
    )
}

/// The planes of a box against a triangle, in batches of up to 4 lanes. `NUMBER[batch][lane]` is the plane's number
/// in the C's loop: 0-4 the triangle's planes, 5-10 the box's (-x +x -y +y -z +z), then for each triangle edge and
/// each box edge two crossed directions.
const BATCHES: usize = 10;
const NUMBER: [[usize; 3]; BATCHES] = {
    let mut n = [[0; 3]; BATCHES];
    n[0] = [0, 1, 1];
    n[1] = [2, 3, 4];
    n[2] = [5, 7, 9];
    n[3] = [6, 8, 10];
    let mut b = 4;
    while b < BATCHES {
        let (axis, sign) = ((b - 4) / 2, (b - 4) % 2);
        let mut edge = 0;
        while edge < 3 {
            n[b][edge] = 11 + (edge * 3 + axis) * 2 + sign;
            edge += 1;
        }
        b += 1;
    }
    n
};
const TRIANGLEPLANES: usize = 29;
/// where the distances of a plane are: batch * 4 + lane
const SLOT: [u8; TRIANGLEPLANES] = {
    let mut s = [0; TRIANGLEPLANES];
    let mut b = 0;
    while b < BATCHES {
        let mut l = 0;
        while l < if b == 0 { 2 } else { 3 } {
            s[NUMBER[b][l]] = (b * 4 + l) as u8;
            l += 1;
        }
        b += 1;
    }
    s
};
/// a batch's lane mask as a mask of plane numbers
const PLANES: [[u32; 8]; BATCHES] = {
    let mut t = [[0; 8]; BATCHES];
    let mut b = 0;
    while b < BATCHES {
        let mut m = 0;
        while m < 8 {
            let mut l = 0;
            while l < if b == 0 { 2 } else { 3 } {
                if m >> l & 1 != 0 {
                    t[b][m] |= 1 << NUMBER[b][l];
                }
                l += 1;
            }
            m += 1;
        }
        b += 1;
    }
    t
};

/// start and end distances of the planes of one box against one triangle
struct Distances {
    start: [__m128; BATCHES],
    end: [__m128; BATCHES],
    /// planes that may shorten the time range
    crossing: u32,
}

impl Distances {
    /// Notes a batch; true if one of the `valid` lanes separates the two for the whole sweep.
    #[inline(always)]
    unsafe fn put(&mut self, b: usize, s: __m128, e: __m128, valid: __m128) -> bool {
        self.start[b] = s;
        self.end[b] = e;
        let zero = _mm_setzero_ps();
        let (s0, e0) = (_mm_cmpge_ps(s, zero), _mm_cmpge_ps(e, zero));
        // moving in and ending in contact is no separation
        let touch = _mm_and_ps(_mm_cmpeq_ps(e, zero), _mm_cmpgt_ps(s, e));
        self.crossing |= PLANES[b][(_mm_movemask_ps(_mm_and_ps(_mm_or_ps(s0, e0), valid)) & 7) as usize];
        _mm_movemask_ps(_mm_and_ps(_mm_andnot_ps(touch, _mm_and_ps(s0, e0)), valid)) & 7 != 0
    }
    #[inline(always)]
    fn get(&self, plane: usize) -> (f32, f32) {
        let i = SLOT[plane] as usize;
        // SAFETY: __m128 is four floats, SLOT is below 4 * BATCHES
        unsafe { (*(self.start.as_ptr() as *const f32).add(i), *(self.end.as_ptr() as *const f32).add(i)) }
    }
}

/// The C's loop over the planes that none separates, in its order: `crossing` has a bit for each plane with a start
/// or end distance >= 0. None if there is no collision.
#[inline(always)]
fn resolve(mut crossing: u64, fraction: f64, impactnudge: f32, distances: impl Fn(usize) -> (f32, f32)) -> Option<Contact> {
    let (mut enterfrac, mut leavefrac) = (-1f32, 1f32);
    let mut plane = None;
    while crossing != 0 {
        let i = crossing.trailing_zeros() as usize;
        crossing &= crossing - 1;
        let (startdist, enddist) = distances(i);
        if startdist >= 0.0 {
            // enter (startdist > enddist, or it would separate)
            let imove = 1.0f32 / (startdist - enddist);
            let f = startdist * imove;
            if enterfrac < f {
                enterfrac = f;
                if enterfrac > leavefrac || ((startdist - impactnudge) * imove) as f64 >= fraction {
                    return None;
                }
                plane = Some(i);
            }
        } else if enddist > 0.0 {
            // leave
            let f = startdist / (startdist - enddist);
            if leavefrac > f {
                leavefrac = f;
                if enterfrac > leavefrac {
                    return None;
                }
            }
        }
    }
    Some(Contact { plane, leavefrac })
}

/// what the C knows about the plane of an impact
struct Impact {
    startplane: [f32; 4],
    endplane: [f32; 4],
    startdist: f32,
    enddist: f32,
    q3surfaceflags: i32,
    texture: *const texture_t,
}

unsafe fn commit_impact(trace: &mut trace_t, p: &Impact, supercontents: i32, impactnudge: f32) {
    if !solid(trace, supercontents) || (trace.skipmaterialflagsmask & material_flags(p.texture)) != 0 {
        return;
    }
    let imove = 1.0f32 / (p.startdist - p.enddist);
    let enterfrac = p.startdist * imove;
    let enterfrac2 = (p.startdist - impactnudge) * imove;
    let ie = 1.0f32 - enterfrac;
    trace.hitsupercontents = supercontents;
    trace.hitq3surfaceflags = p.q3surfaceflags;
    trace.hittexture = p.texture;
    trace.fraction = bound01(enterfrac2) as f64;
    trace.plane.normal_and_dist = std::array::from_fn(|k| p.startplane[k] * ie + p.endplane[k] * enterfrac);
}

/// The sweep starts inside. `depth` is the plane with the largest start distance <= 0 (the first of equals), that
/// distance and its texture.
unsafe fn commit_inside(trace: &mut trace_t, supercontents: i32, leavefrac: f32, depth: Option<([f32; 3], f32, *const texture_t)>) {
    let (normal, startdepth, texture) = depth.unwrap_or(([0.0; 3], 1.0, std::ptr::null()));
    trace.startsupercontents |= supercontents;
    if !solid(trace, supercontents) || (trace.skipmaterialflagsmask & material_flags(texture)) != 0 {
        return;
    }
    trace.startsolid = true;
    if leavefrac < 1.0 {
        trace.allsolid = true;
    }
    trace.plane.normal_and_dist = [0.0; 4];
    if trace.startdepth > startdepth as f64 {
        trace.startdepth = startdepth as f64;
        trace.startdepthnormal = normal.map(|x| x as f64);
        trace.starttexture = texture;
    }
}

#[inline(always)]
fn solid(trace: &trace_t, supercontents: i32) -> bool {
    (trace.hitsupercontentsmask & supercontents) != 0 && (trace.skipsupercontentsmask & supercontents) == 0
}

/// index of the largest of the distances that are <= 0, the first of equals
#[inline(always)]
fn deepest(n: usize, startdist: impl Fn(usize) -> f32) -> Option<usize> {
    let mut best = None;
    let mut depth = 0f32;
    for i in 0..n {
        let d = startdist(i);
        if d <= 0.0 && (best.is_none() || depth < d) {
            depth = d;
            best = Some(i);
        }
    }
    best
}

impl Mover {
    /// # Safety
    /// Valid brushes with the same counts, which outlive the Mover.
    pub(crate) unsafe fn new(ts: *const colbrushf_t, te: *const colbrushf_t) -> Mover {
        let zero = _mm_setzero_ps();
        if (*ts).isaabb != STANDARD_BOX || (*te).isaabb != STANDARD_BOX {
            return Mover { ts, te, slo: zero, shi: zero, elo: zero, ehi: zero, simple: false };
        }
        // (one by one: a wider load would have to wait for the box's fresh 4-byte stores)
        let corner = |b: *const colbrushf_t, i: usize| {
            let v = (*(*b).points.add(i)).v;
            _mm_setr_ps(v[0], v[1], v[2], 0.0)
        };
        let (slo, shi, elo, ehi) = (corner(ts, 0), corner(ts, 7), corner(te, 0), corner(te, 7));
        // (an inside-out box is for the scalar version too)
        let inside_out = _mm_movemask_ps(_mm_or_ps(_mm_cmpgt_ps(slo, shi), _mm_cmpgt_ps(elo, ehi))) & 7 != 0;
        let simple = bounded(slo) && bounded(shi) && bounded(elo) && bounded(ehi) && !inside_out;
        Mover { ts, te, slo, shi, elo, ehi, simple }
    }

    /// Collision_TraceBrushBrushFloat against a brush that doesn't move.
    ///
    /// # Safety
    /// Valid trace and brush.
    #[inline(always)]
    pub(crate) unsafe fn brush(&self, trace: *mut trace_t, other: *const colbrushf_t, impactnudge: f32) {
        let os = &*other;
        if self.simple && os.hasaabbplanes == PLANES_WITH_FURTHEST && os.numplanes as usize <= MAXPLANES {
            self.map_brush(&mut *trace, os, impactnudge);
        } else {
            brush_brush_scalar(trace, self.ts, self.te, other, other, impactnudge);
        }
    }

    /// The box against a brush from xrs_collision_newbrushfromplanes: only the brush's own planes count, and how far
    /// the brush reaches along each is known, so its points are never read.
    unsafe fn map_brush(&self, trace: &mut trace_t, os: &colbrushf_t, impactnudge: f32) {
        // contents that can't stop this trace and are already noted: nothing to find out
        if !solid(trace, os.supercontents) && (os.supercontents & !trace.startsupercontents) == 0 {
            return;
        }
        let n = os.numplanes.max(0) as usize;
        // start and end distance of each plane
        let mut dist: [MaybeUninit<[f32; 2]>; MAXPLANES] = [const { MaybeUninit::uninit() }; MAXPLANES];
        let mut crossing = 0u64;
        for i in 0..n {
            let p = os.planes.add(i);
            let normal = _mm_loadu_ps((*p).__bindgen_anon_1.normal_and_dist.as_ptr());
            let furthest = _mm_load1_ps(plane_furthest(p));
            let s = _mm_min_ps(_mm_mul_ps(self.slo, normal), _mm_mul_ps(self.shi, normal));
            let e = _mm_min_ps(_mm_mul_ps(self.elo, normal), _mm_mul_ps(self.ehi, normal));
            // (x + y) + z of both, in the low two lanes
            let xy = _mm_unpacklo_ps(s, e);
            let z = _mm_unpackhi_ps(s, e);
            let d = _mm_sub_ps(_mm_add_ps(_mm_add_ps(xy, _mm_movehl_ps(xy, xy)), z), furthest);
            _mm_storel_epi64(dist[i].as_mut_ptr() as *mut __m128i, _mm_castps_si128(d));
            let outside = _mm_movemask_ps(_mm_cmpge_ps(d, _mm_setzero_ps())) & 3;
            if outside == 3 {
                let (startdist, enddist) = (_mm_cvtss_f32(d), _mm_cvtss_f32(_mm_shuffle_ps::<1>(d, d)));
                // moving in and ending in contact is no separation
                if !(enddist == 0.0 && startdist > enddist) {
                    return;
                }
            }
            crossing |= ((outside != 0) as u64) << i;
        }
        let dist = |i: usize| {
            let d = dist[i].assume_init();
            (d[0], d[1])
        };
        let Some(contact) = resolve(crossing, trace.fraction, impactnudge, dist) else { return };
        let exact = |i: usize| {
            let p = &*os.planes.add(i);
            let nd = p.__bindgen_anon_1.normal_and_dist;
            let plane = [nd[0], nd[1], nd[2], *plane_furthest(p)];
            let (mut s, e) = dist(i);
            // (a precaution: of equal products minps takes the high corner's, as the C's loop ends up doing)
            if s == 0.0 {
                s = nearest(&[nd[0], nd[1], nd[2]], slice((*self.ts).points, 8)) - plane[3];
            }
            Impact { startplane: plane, endplane: plane, startdist: s, enddist: e, q3surfaceflags: p.q3surfaceflags, texture: p.texture }
        };
        if let Some(i) = contact.plane {
            commit_impact(trace, &exact(i), os.supercontents, impactnudge);
        } else {
            let depth = deepest(n, |i| dist(i).0).map(|i| {
                let p = exact(i);
                ([p.startplane[0], p.startplane[1], p.startplane[2]], p.startdist, p.texture)
            });
            commit_inside(trace, os.supercontents, contact.leavefrac, depth);
        }
    }

    /// Collision_TraceBrushTriangleFloat.
    ///
    /// # Safety
    /// Valid trace, 3-float vertices.
    #[inline(always)]
    pub(crate) unsafe fn triangle(&self, trace: *mut trace_t, v: [*const f32; 3], surface: &Surface, sides: TriangleSides, impactnudge: f32) {
        if !self.simple || !self.box_triangle(&mut *trace, v, surface, sides, impactnudge) {
            brush_triangle_scalar(trace, self.ts, self.te, v, surface, sides, impactnudge);
        }
    }

    /// False, with nothing done, if this is a case for the scalar version.
    unsafe fn box_triangle(&self, trace: &mut trace_t, v: [*const f32; 3], surface: &Surface, sides: TriangleSides, impactnudge: f32) -> bool {
        if !solid(trace, surface.supercontents) && (surface.supercontents & !trace.startsupercontents) == 0 {
            return true;
        }
        let zero = _mm_setzero_ps();
        let all = _mm_castsi128_ps(_mm_set1_epi32(-1));
        let p = [snap3(load3(v[0])), snap3(load3(v[1])), snap3(load3(v[2]))];
        let lo = _mm_min_ps(_mm_min_ps(p[0], p[1]), p[2]);
        let hi = _mm_max_ps(_mm_max_ps(p[0], p[1]), p[2]);
        if !bounded(p[0]) || !bounded(p[1]) || !bounded(p[2]) {
            return false;
        }
        let mut d = Distances { start: [zero; BATCHES], end: [zero; BATCHES], crossing: 0 };
        // the box's planes: cheapest, and they separate most triangles that are not hit
        if d.put(2, _mm_sub_ps(lo, self.shi), _mm_sub_ps(lo, self.ehi), all) | d.put(3, _mm_sub_ps(self.slo, hi), _mm_sub_ps(self.elo, hi), all) {
            return true;
        }

        // the triangle's front and back
        let [a, b, c] = [xyz(p[0]), xyz(p[1]), xyz(p[2])];
        let mut n0 = cross(&sub(&a, &b), &sub(&c, &b));
        if dot(&n0, &n0) < 0.0001f32 {
            return false; // degenerate: has no planes of its own
        }
        normalize(&mut n0);
        let (slo, shi) = (Soa::splat(self.slo), Soa::splat(self.shi));
        let (elo, ehi) = (Soa::splat(self.elo), Soa::splat(self.ehi));
        let n = Soa { x: _mm_set1_ps(n0[0]), y: _mm_set1_ps(n0[1]), z: _mm_set1_ps(n0[2]) };
        // points a, b, c, c in the lanes
        let (ab0, ab1) = (_mm_unpacklo_ps(p[0], p[1]), _mm_unpackhi_ps(p[0], p[1]));
        let points = Soa {
            x: _mm_shuffle_ps::<0b00_00_01_00>(ab0, p[2]),
            y: _mm_shuffle_ps::<0b01_01_11_10>(ab0, p[2]),
            z: _mm_shuffle_ps::<0b10_10_01_00>(ab1, p[2]),
        };
        let along = points.dot(n);
        let near = _mm_min_ps(_mm_min_ps(along, _mm_shuffle_ps::<0b01_01_01_01>(along, along)), _mm_movehl_ps(along, along));
        let far = _mm_max_ps(_mm_max_ps(along, _mm_shuffle_ps::<0b01_01_01_01>(along, along)), _mm_movehl_ps(along, along));
        let ((snear, sfar), (enear, efar)) = (box_range(&slo, &shi, &n), box_range(&elo, &ehi, &n));
        // lanes: front, back, front, back
        let pair = |front: __m128, back: __m128| {
            let t = _mm_unpacklo_ps(front, back);
            _mm_movelh_ps(t, t)
        };
        if d.put(0, pair(_mm_sub_ps(snear, far), _mm_sub_ps(near, sfar)), pair(_mm_sub_ps(enear, far), _mm_sub_ps(near, efar)), all) {
            return true;
        }

        // its three sides; the edges are c - a, a - b, b - c
        let turn = |v: __m128| _mm_sub_ps(_mm_shuffle_ps::<0b01_01_00_10>(v, v), v);
        let edges = Soa { x: turn(points.x), y: turn(points.y), z: turn(points.z) };
        let side = match sides {
            TriangleSides::Perpendicular => edges.cross(n).normalize(),
            TriangleSides::Bevel => edges.cross(n).normalize().add(n).normalize(),
            TriangleSides::Axial => {
                let best = main_axis(&n0);
                let sign = _mm_set1_ps(if n0[best] < 0.0 { -1.0 } else { 1.0 });
                let (mut e, mut axis) = (edges, Soa { x: zero, y: zero, z: zero });
                match best {
                    0 => (e.x, axis.x) = (zero, sign),
                    1 => (e.y, axis.y) = (zero, sign),
                    _ => (e.z, axis.z) = (zero, sign),
                }
                e.cross(axis).normalize()
            }
        };
        let corner = [Soa::splat(p[0]), Soa::splat(p[1]), Soa::splat(p[2])];
        let reach = |n: &Soa| {
            let (da, db, dc) = (corner[0].dot(*n), corner[1].dot(*n), corner[2].dot(*n));
            (_mm_min_ps(_mm_min_ps(da, db), dc), _mm_max_ps(_mm_max_ps(da, db), dc))
        };
        let (_, far) = reach(&side);
        if d.put(1, _mm_sub_ps(box_range(&slo, &shi, &side).0, far), _mm_sub_ps(box_range(&elo, &ehi, &side).0, far), all) {
            return true;
        }

        // the triangle's edges crossed with the box's, both ways round
        let flip = |v: __m128| _mm_xor_ps(v, _mm_set1_ps(-0.0));
        for axis in 0..3 {
            let n = match axis {
                0 => Soa { x: zero, y: edges.z, z: flip(edges.y) },
                1 => Soa { x: flip(edges.z), y: zero, z: edges.x },
                _ => Soa { x: edges.y, y: flip(edges.x), z: zero },
            };
            let len2 = n.dot(n);
            let valid = _mm_cmpge_ps(len2, _mm_set1_ps(EDGECROSS_MINLENGTH2));
            let il = inverse_length(len2);
            let n = Soa { x: _mm_mul_ps(n.x, il), y: _mm_mul_ps(n.y, il), z: _mm_mul_ps(n.z, il) };
            let (near, far) = reach(&n);
            let ((snear, sfar), (enear, efar)) = (box_range(&slo, &shi, &n), box_range(&elo, &ehi, &n));
            let b = 4 + axis * 2;
            if d.put(b, _mm_sub_ps(snear, far), _mm_sub_ps(enear, far), valid) | d.put(b + 1, _mm_sub_ps(near, sfar), _mm_sub_ps(near, efar), valid) {
                return true;
            }
        }

        let Some(contact) = resolve(d.crossing as u64, trace.fraction, impactnudge, |i| d.get(i)) else { return true };
        let own = |i: usize| match i {
            0 => n0,
            1 => n0.map(|x| -x),
            _ => side.lane(i - 2),
        };
        let pts = [colpointf_t { v: a }, colpointf_t { v: b }, colpointf_t { v: c }];
        let (ts, te) = (&*self.ts, &*self.te);
        let exact_start = |n: &[f32; 3], startdist: f32| if startdist == 0.0 { nearest(n, slice(ts.points, 8)) - furthest(n, &pts) } else { startdist };
        if let Some(i) = contact.plane {
            let (mut q3surfaceflags, mut texture) = (surface.q3surfaceflags, surface.texture);
            let (sn, en) = if i < 5 {
                (own(i), own(i))
            } else if i < 11 {
                let (s, e) = (&*ts.planes.add(i - 5), &*te.planes.add(i - 5));
                (q3surfaceflags, texture) = (s.q3surfaceflags, s.texture);
                (s.__bindgen_anon_1.__bindgen_anon_1.normal, e.__bindgen_anon_1.__bindgen_anon_1.normal)
            } else {
                let pair = (i - 11) / 2;
                let edge = edges.lane(pair / 3);
                let crossed = |t: &[f32; 3]| {
                    let mut n = if (i - 11) % 2 != 0 { cross(t, &edge) } else { cross(&edge, t) };
                    normalize(&mut n);
                    n
                };
                (crossed(&(*ts.edgedirs.add(pair % 3)).v), crossed(&(*te.edgedirs.add(pair % 3)).v))
            };
            let (startdist, enddist) = d.get(i);
            let impact = Impact {
                startplane: [sn[0], sn[1], sn[2], furthest(&sn, &pts)],
                endplane: [en[0], en[1], en[2], furthest(&en, &pts)],
                startdist: exact_start(&sn, startdist),
                enddist,
                q3surfaceflags,
                texture,
            };
            commit_impact(trace, &impact, surface.supercontents, impactnudge);
        } else {
            let depth = deepest(5, |i| d.get(i).0).map(|i| (own(i), exact_start(&own(i), d.get(i).0), surface.texture));
            commit_inside(trace, surface.supercontents, contact.leavefrac, depth);
        }
        true
    }
}

/// all of x, y, z finite and small enough for the vector code
#[inline(always)]
unsafe fn bounded(v: __m128) -> bool {
    _mm_movemask_ps(_mm_cmplt_ps(_mm_andnot_ps(_mm_set1_ps(-0.0), v), _mm_set1_ps(LIMIT))) & 7 == 7
}

/// true if a brush's numbers are all fit for `map_brush`
pub(crate) fn fit(planes: &[colplanef_t], points: &[[f32; 3]]) -> bool {
    let small = |v: &[f32], limit: f32| v.iter().all(|x| x.abs() < limit);
    planes.iter().all(|p| small(unsafe { &p.__bindgen_anon_1.__bindgen_anon_1.normal }, 2.0)) && points.iter().all(|p| small(p, LIMIT))
}
