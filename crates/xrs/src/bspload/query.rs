// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What is where in the BSP tree of a map: the leaf of a point, the leafs a box touches and whether they can be
//! seen, what can be seen from a place, a position with some space around it. All BSP formats use these.

use super::hull::{normal_dist, side_of};
use crate::sys::{mleaf_s, mnode_s, model_t, mplane_s, msurface_s, vec3_t};
use core::ffi::{c_int, c_uchar};
use core::mem::MaybeUninit;
use core::ptr::null;

const SUPERCONTENTS_SOLID: c_int = 1;

/// The root node of the model. A submodel in a Quake 2 map can be nothing but a leaf; the C reads before the nodes then.
#[inline(always)]
unsafe fn root(model: *const model_t) -> *const mnode_s {
    let n = (*model).brushq1.hulls[0].firstclipnode as isize;
    if n >= 0 { (*model).brush.data_nodes.offset(n) } else { (*model).brush.data_leafs.offset(-1 - n) as *const mnode_s }
}

#[inline(always)]
unsafe fn leaf_at(model: *const model_t, p: &[f32; 3]) -> *const mleaf_s {
    let mut node = root(model);
    while !(*node).plane.is_null() {
        node = *(*node).children.get_unchecked(side_of((*node).plane, p));
    }
    node as *const mleaf_s
}

/// Mod_BSP_PointInLeaf
///
/// # Safety
/// `model` is NULL or a loaded map, `p` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_pointinleaf(model: *const model_t, p: *const vec3_t) -> *const mleaf_s {
    if model.is_null() { null() } else { leaf_at(model, &*p) }
}

#[inline(always)]
fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// BoxOnPlaneSide: 1 if the box is in front of the plane, 2 if behind, 3 if both, 0 if something is NaN
#[inline(always)]
unsafe fn box_side(mins: &[f32; 3], maxs: &[f32; 3], plane: *const mplane_s) -> usize {
    let (normal, dist) = normal_dist(plane);
    let axis = (*plane).type_ as u32 as usize;
    let (near, far) = if axis < 3 {
        (maxs[axis], mins[axis])
    } else {
        // the corners furthest to the front and to the back
        let behind = |i: usize| (*plane).signbits >> i & 1 != 0;
        let front = core::array::from_fn(|i| if behind(i) { mins[i] } else { maxs[i] });
        let back = core::array::from_fn(|i| if behind(i) { maxs[i] } else { mins[i] });
        (dot(&normal, &front), dot(&normal, &back))
    };
    (near >= dist) as usize | ((far < dist) as usize) << 1
}

/// Visits the leafs a box touches, back sides first, until `visit` returns true. Returns that, or -1 for a box with
/// NaNs. As in the C, a branch is skipped when 1024 are waiting.
#[inline(always)]
unsafe fn box_leafs(model: *const model_t, mins: &[f32; 3], maxs: &[f32; 3], mut visit: impl FnMut(*const mleaf_s) -> bool) -> c_int {
    let mut waiting = [const { MaybeUninit::<*const mnode_s>::uninit() }; 1024];
    let mut count = 0;
    let mut node = root(model);
    loop {
        if !(*node).plane.is_null() {
            node = match box_side(mins, maxs, (*node).plane) {
                0 => return -1,
                3 => {
                    if let Some(slot) = waiting.get_mut(count) {
                        slot.write((*node).children[0]);
                        count += 1;
                    }
                    (*node).children[1]
                }
                side => (*node).children[side - 1],
            };
            continue;
        }
        if visit(node as *const mleaf_s) {
            return 1;
        }
        if count == 0 {
            return 0;
        }
        count -= 1;
        node = waiting[count].assume_init();
    }
}

/// Mod_BSP_FindBoxClusters: how many leafs the box touches; the clusters of the first `max` go to `list`
///
/// # Safety
/// `model` is a loaded map, `mins` and `maxs` valid, `list` has room for `max`.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_findboxclusters(model: *const model_t, mins: *const vec3_t, maxs: *const vec3_t, max: c_int, list: *mut c_int) -> c_int {
    if (*model).brush.num_pvsclusters == 0 {
        return -1;
    }
    let mut count = 0;
    let r = box_leafs(model, &*mins, &*maxs, |leaf| {
        if count < max {
            *list.add(count as usize) = (*leaf).clusterindex;
        }
        count += 1;
        false
    });
    if r < 0 { r } else { count }
}

/// CHECKPVSBIT
#[inline(always)]
unsafe fn bit(pvs: *const c_uchar, i: isize) -> bool {
    i >= 0 && *pvs.offset(i >> 3) >> (i & 7) & 1 != 0
}

/// Mod_BSP_BoxTouchingPVS: is a leaf the box touches in a cluster with its bit set
///
/// # Safety
/// As xrs_bsp_findboxclusters, `pvs` has a bit for each cluster.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_boxtouchingpvs(model: *const model_t, pvs: *const c_uchar, mins: *const vec3_t, maxs: *const vec3_t) -> c_int {
    if (*model).brush.num_pvsclusters == 0 {
        return 1;
    }
    box_leafs(model, &*mins, &*maxs, |leaf| bit(pvs, (*leaf).clusterindex as isize))
}

/// Mod_BSP_BoxTouchingLeafPVS: is the bit of a leaf the box touches set
///
/// # Safety
/// As xrs_bsp_findboxclusters, `pvs` has a bit for each leaf.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_boxtouchingleafpvs(model: *const model_t, pvs: *const c_uchar, mins: *const vec3_t, maxs: *const vec3_t) -> c_int {
    if (*model).brush.num_leafs == 0 {
        return 1;
    }
    let leafs = (*model).brush.data_leafs;
    box_leafs(model, &*mins, &*maxs, |leaf| bit(pvs, leaf.offset_from(leafs)))
}

/// Mod_BSP_BoxTouchingVisibleLeafs: is a leaf the box touches visible
///
/// # Safety
/// As xrs_bsp_findboxclusters, `visible` has a byte for each leaf.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_boxtouchingvisibleleafs(model: *const model_t, visible: *const c_uchar, mins: *const vec3_t, maxs: *const vec3_t) -> c_int {
    if (*model).brush.num_leafs == 0 {
        return 1;
    }
    let leafs = (*model).brush.data_leafs;
    box_leafs(model, &*mins, &*maxs, |leaf| *visible.offset(leaf.offset_from(leafs)) != 0)
}

/// the row of the visibility table for a leaf; NULL if it is in no cluster
#[inline(always)]
unsafe fn pvs_row(model: *const model_t, leaf: *const mleaf_s) -> *mut c_uchar {
    let brush = &raw const (*model).brush;
    if (*leaf).clusterindex >= 0 {
        (*brush).data_pvsclusters.wrapping_offset((*leaf).clusterindex.wrapping_mul((*brush).num_pvsclusterbytes) as isize)
    } else {
        core::ptr::null_mut()
    }
}

/// Mod_BSP_GetPVS: the clusters that are visible from a point; NULL if it is in none
///
/// # Safety
/// `model` is a loaded map, `p` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_getpvs(model: *const model_t, p: *const vec3_t) -> *mut c_uchar {
    pvs_row(model, leaf_at(model, &*p))
}

/// Mod_BSP_FatPVS_RecursiveBSPNode: adds what is visible from all leafs within `radius` of `org` to `buffer`
///
/// # Safety
/// `model` is a loaded map, `org` valid, `buffer` has the `bytes` of a row of its visibility table.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_fatpvs(model: *const model_t, org: *const vec3_t, radius: f32, buffer: *mut c_uchar, bytes: c_int) {
    if bytes <= 0 {
        return;
    }
    let out = core::slice::from_raw_parts_mut(buffer, bytes as usize);
    // leafs next to each other are often in the same cluster
    let mut last = null();
    spread(root(model), &*org, radius, &mut |leaf| {
        let row = pvs_row(model, leaf) as *const c_uchar;
        if !row.is_null() && row != last {
            last = row;
            for (o, &r) in out.iter_mut().zip(core::slice::from_raw_parts(row, bytes as usize)) {
                *o |= r;
            }
        }
    });
}

/// PlaneDiff
#[inline(always)]
unsafe fn plane_diff(p: &[f32; 3], plane: *const mplane_s) -> f32 {
    let (normal, dist) = normal_dist(plane);
    let axis = (*plane).type_;
    (if axis < 3 { *p.get_unchecked(axis as usize) } else { dot(p, &normal) }) - dist
}

unsafe fn spread(mut node: *const mnode_s, org: &[f32; 3], radius: f32, visit: &mut impl FnMut(*const mleaf_s)) {
    while !(*node).plane.is_null() {
        let d = plane_diff(org, (*node).plane);
        node = if d > radius {
            (*node).children[0]
        } else if d < -radius {
            (*node).children[1]
        } else {
            spread((*node).children[0], org, radius, visit);
            (*node).children[1]
        };
    }
    visit(node as *const mleaf_s);
}

/// findnonsolidlocationinfo_t: a sphere, and which way to move it out of the closest solid surface in reach
struct Nudge {
    model: *const model_t,
    center: [f32; 3],
    radius: f32,
    nudge: [f32; 3],
    bestdist: f32,
}

#[inline(always)]
fn sub(a: &[f32; 3], b: &[f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline(always)]
fn cross(a: &[f32; 3], b: &[f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// VectorNormalize, whose square root is a double
#[inline(always)]
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let mut l = dot(&v, &v);
    if l != 0.0 {
        l = (1.0 / (l as f64).sqrt()) as f32;
    }
    v.map(|x| x * l)
}

impl Nudge {
    /// a point of the surface, seen from it to the center
    #[inline(always)]
    fn offer(&mut self, point: [f32; 3]) {
        let dist = (dot(&point, &point) as f64).sqrt() as f32;
        if self.bestdist > dist {
            self.bestdist = dist;
            let scale = self.radius / dist;
            self.nudge = point.map(|x| x * scale);
        }
    }

    /// Mod_BSP_FindNonSolidLocation_r_Triangle
    fn triangle(&mut self, vert: [&[f32; 3]; 3]) {
        let c = self.center;
        let (e0, e1) = (sub(vert[1], vert[0]), sub(vert[2], vert[1]));
        let normal = cross(&e1, &e0);
        if normal == [0.0; 3] {
            return;
        }
        let normal = normalize(normal);
        let f = dot(&c, &normal) - dot(vert[0], &normal);
        // (false for NaN)
        if !(f <= self.bestdist && f >= -self.bestdist) {
            return;
        }
        let edges = [normalize(e0), normalize(e1), normalize(sub(vert[0], vert[2]))];
        let inside = (0..3).all(|i| {
            let n = cross(&normal, &edges[i]);
            dot(&c, &n) < dot(vert[i], &n)
        });
        if inside {
            // we got lucky, the center is within the face
            let dist = if f < 0.0 { -f } else { f };
            if self.bestdist > dist {
                self.bestdist = dist;
                // (the C has a case for each sign, which come to the same)
                let scale = self.radius - f;
                self.nudge = normal.map(|x| x * scale);
            }
            return;
        }
        // check which edge or vertex the center is nearest
        let mut i = 0;
        while i < 3 {
            let f = dot(&c, &edges[i]);
            // (always the first two vertices, as in the C)
            if f >= dot(vert[0], &edges[i]) && f <= dot(vert[1], &edges[i]) {
                self.offer(core::array::from_fn(|k| c[k] + -f * edges[i][k]));
                // skip both vertex checks (both are further away than this edge)
                i += 1;
            } else {
                self.offer(sub(&c, vert[i]));
            }
            i += 1;
        }
    }

    unsafe fn surface(&mut self, surface: &msurface_s) {
        let Some(texture) = surface.texture.as_ref() else { return };
        if texture.supercontents & SUPERCONTENTS_SOLID == 0 {
            return;
        }
        let mesh = &raw const (*self.model).surfmesh;
        for k in 0..surface.num_triangles as isize {
            let element = &*((*mesh).data_element3i.offset(3 * (surface.num_firsttriangle as isize + k)) as *const [c_int; 3]);
            self.triangle(element.map(|v| &*((*mesh).data_vertex3f.offset(3 * v as isize) as *const [f32; 3])));
        }
    }

    /// Mod_BSP_FindNonSolidLocation_r; what is found in front makes the search behind smaller
    unsafe fn search(&mut self, mut node: *const mnode_s) {
        while !(*node).plane.is_null() {
            let f = plane_diff(&self.center, (*node).plane);
            if f >= -self.bestdist {
                self.search((*node).children[0]);
            }
            if !(f <= self.bestdist) {
                return;
            }
            node = (*node).children[1];
        }
        let leaf = &*(node as *const mleaf_s);
        for i in 0..leaf.numleafsurfaces.max(0) as usize {
            self.surface(&*(*self.model).data_surfaces.offset(*leaf.firstleafsurface.add(i) as isize));
        }
    }
}

/// Mod_BSP_FindNonSolidLocation: moves a sphere out of solid surfaces
///
/// # Safety
/// `model` is NULL or a loaded map, `center` and `out` valid (may be the same).
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_findnonsolidlocation(model: *const model_t, center: *const vec3_t, out: *mut vec3_t, radius: f32) {
    let mut n = Nudge { model, center: *center, radius, nudge: [0.0; 3], bestdist: radius };
    if !model.is_null() {
        for _ in 0..10 {
            n.nudge = [0.0; 3];
            n.bestdist = radius;
            n.search(root(model));
            for i in 0..3 {
                n.center[i] += n.nudge[i];
            }
            if !(n.bestdist < radius) {
                break;
            }
        }
    }
    *out = n.center;
}

/// Mod_Q3BSP_TraceLineOfSight_RecursiveNodeCheck: 0 if the line ends in open space, 1 if it is all in solid leafs,
/// 2 if it hits something, which stores where in `endpos`. Solid to open is not a hit: usually the eye is in solid
/// then, and should see the target anyway.
unsafe fn sight(mut node: *const mnode_s, mut p1: [f64; 3], p2: [f64; 3], endpos: &mut [f64; 3]) -> c_int {
    // where this part of the line begins, if there is an open part before it
    let mut open = None;
    loop {
        if (*node).plane.is_null() {
            let solid = (*(node as *const mleaf_s)).clusterindex < 0;
            return match open {
                Some(mid) if solid => {
                    *endpos = mid;
                    2
                }
                _ => solid as c_int,
            };
        }
        let plane = (*node).plane;
        let (normal, dist) = normal_dist(plane);
        let axis = (*plane).type_;
        let distance = |p: &[f64; 3]| {
            (if axis < 3 { *p.get_unchecked(axis as usize) } else { normal[0] as f64 * p[0] + normal[1] as f64 * p[1] + normal[2] as f64 * p[2] }) - dist as f64
        };
        let (t1, t2) = (distance(&p1), distance(&p2));
        let side = (t1 < 0.0) as usize;
        if if side == 1 { t2 < 0.0 } else { t2 >= 0.0 } {
            node = (*node).children[side];
            continue;
        }
        let midf = t1 / (t1 - t2);
        let mid = core::array::from_fn(|i| p1[i] + midf * (p2[i] - p1[i]));
        // near side first
        match sight((*node).children[side], p1, mid, endpos) {
            0 => {}
            1 if open.is_some() => {
                *endpos = p1;
                return 2;
            }
            hit => return hit,
        }
        node = (*node).children[side ^ 1];
        p1 = mid;
        open = Some(mid);
    }
}

/// The part of Mod_Q3BSP_TraceLineOfSight that only looks at the BSP tree: does the line end, or hit something, in
/// the box
///
/// # Safety
/// `model` is a loaded map, the vectors are valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3bsp_tracelineofsight(model: *const model_t, start: *const vec3_t, end: *const vec3_t, acceptmins: *const vec3_t, acceptmaxs: *const vec3_t) -> bool {
    let end = (*end).map(f64::from);
    let mut endpos = end;
    sight((*model).brush.data_nodes, (*start).map(f64::from), end, &mut endpos);
    (0..3).all(|i| endpos[i] <= (*acceptmaxs)[i] as f64 && endpos[i] >= (*acceptmins)[i] as f64)
}
