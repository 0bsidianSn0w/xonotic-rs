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

//! Traces through Quake 1, Half-Life and BSP2 maps: lines through the clipping hulls the map compiler made for
//! three sizes of box, or against the polygons if the texture that was hit matters.
//!
//! The trees have no loops and aren't deeper than `tree::MAX_DEPTH`, the loaders check that, so the recursion ends.
//! Only the near side of a split recurses; the far side continues in the loop, and what its result means for the
//! split is remembered in `behind`.

use crate::sys::{hull_s, mclipnode_s, mleaf_s, mnode_s, model_t, mplane_s, texture_s, trace_t, vec3_t};
use core::ffi::c_int;
use core::ptr::write_bytes;

const CONTENTS_SOLID: c_int = -2;
const CONTENTS_WATER: c_int = -3;
const CONTENTS_SLIME: c_int = -4;
const CONTENTS_LAVA: c_int = -5;
const CONTENTS_SKY: c_int = -6;

const SOLID: c_int = 1;
const WATER: c_int = 2;
const SLIME: c_int = 4;
const LAVA: c_int = 8;
const SKY: c_int = 0x10;
const NODROP: c_int = 0x80;
const OPAQUE: c_int = 0x1000;
const LIQUIDS: c_int = LAVA | SLIME | WATER;

/// Mod_Q1BSP_SuperContentsFromNativeContents (the C has its own, which gcc can inline there)
#[inline(always)]
pub(crate) fn contents_from_native(native: c_int) -> c_int {
    match native {
        CONTENTS_SOLID => SOLID | OPAQUE,
        CONTENTS_WATER => WATER,
        CONTENTS_SLIME => SLIME,
        CONTENTS_LAVA => LAVA | NODROP,
        // to match behaviour of Q3 maps, sky counts as opaque
        CONTENTS_SKY => SKY | NODROP | OPAQUE,
        _ => 0,
    }
}

/// xrs_q1trace_t of model_brush.c: the textures that hulls report, and the cvars for traces
#[repr(C)]
pub struct Settings {
    pub solid: *const texture_s,
    pub sky: *const texture_s,
    pub lava: *const texture_s,
    pub slime: *const texture_s,
    pub water: *const texture_s,
    /// collision_impactnudge
    pub impactnudge: f32,
    /// mod_q1bsp_zero_hullsize_cutoff: boxes less wide than this trace as a line
    pub zerohull: f32,
    /// mod_q1bsp_traceoutofsolid
    pub traceoutofsolid: c_int,
    /// sv_gameplayfix_q1bsptracelinereportstexture
    pub reporttexture: c_int,
}
const _: () = assert!(size_of::<usize>() != 8 || size_of::<Settings>() == 56);

#[derive(Clone, Copy, PartialEq)]
enum State {
    Empty,
    Solid,
    Done,
}

/// RecursiveHullCheckTraceInfo_t: the line in model space, in doubles for accuracy
struct Line<'a> {
    trace: &'a mut trace_t,
    settings: &'a Settings,
    start: [f64; 3],
    end: [f64; 3],
    dist: [f64; 3],
}

#[inline(always)]
pub(crate) unsafe fn normal_dist(plane: *const mplane_s) -> ([f32; 3], f32) {
    let nd = (*plane).__bindgen_anon_1.normal_and_dist;
    ([nd[0], nd[1], nd[2]], nd[3])
}

/// the product of a plane normal and a point in doubles
#[inline(always)]
fn dot(n: &[f32; 3], p: &[f64; 3]) -> f64 {
    n[0] as f64 * p[0] + n[1] as f64 * p[1] + n[2] as f64 * p[2]
}

#[inline(always)]
fn dotf(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// how far two points are in front of a plane
#[inline(always)]
pub(crate) unsafe fn distances(plane: *const mplane_s, a: &[f64; 3], b: &[f64; 3]) -> (f64, f64) {
    let (normal, dist) = normal_dist(plane);
    let axis = (*plane).type_;
    // planes that face along an axis (with type below 3) are faster
    if axis < 3 {
        let axis = axis as usize;
        (*a.get_unchecked(axis) - dist as f64, *b.get_unchecked(axis) - dist as f64)
    } else {
        (dot(&normal, a) - dist as f64, dot(&normal, b) - dist as f64)
    }
}

/// which child of a node a point is in
#[inline(always)]
pub(crate) unsafe fn side_of(plane: *const mplane_s, p: &[f32; 3]) -> usize {
    let (normal, dist) = normal_dist(plane);
    let axis = (*plane).type_;
    ((if axis < 3 { *p.get_unchecked(axis as usize) } else { dotf(&normal, p) }) < dist) as usize
}

/// the C's bound(): NaN gives the lower limit
#[inline(always)]
fn bound(min: f64, x: f64, max: f64) -> f64 {
    if x >= min {
        if x < max { x } else { max }
    } else {
        min
    }
}

impl Line<'_> {
    #[inline(always)]
    fn at(&self, fraction: f64) -> [f64; 3] {
        core::array::from_fn(|i| self.start[i] + fraction * self.dist[i])
    }

    /// what is where the line starts, and which liquids and open space it passes
    #[inline(always)]
    fn passes(&mut self, contents: c_int) {
        let t = &mut *self.trace;
        if !t.startfound {
            t.startfound = true;
            t.startsupercontents |= contents;
        }
        t.inwater |= contents & LIQUIDS != 0;
        t.inopen |= contents == 0;
    }

    /// is this leaf something that stops the trace
    #[inline(always)]
    fn stops(&mut self, contents: c_int) -> State {
        let t = &mut *self.trace;
        if contents & t.hitsupercontentsmask != 0 {
            // if the first leaf is solid, set startsolid
            t.startsolid |= t.allsolid;
            State::Solid
        } else {
            t.allsolid = false;
            State::Empty
        }
    }

    /// the impact on the plane that is already in the trace, nudged off the surface a bit
    #[inline(always)]
    fn impact(&mut self) {
        // SAFETY: both fields of the union are four floats
        let [x, y, z, dist] = unsafe { self.trace.plane.normal_and_dist };
        let normal = [x, y, z];
        let t1 = dot(&normal, &self.start) - dist as f64;
        let t2 = dot(&normal, &self.end) - dist as f64;
        self.trace.fraction = bound(0.0, (t1 - self.settings.impactnudge as f64) / (t1 - t2), 1.0);
    }
}

/// Mod_Q1BSP_RecursiveHullCheck, from clipnode (or contents, if negative) `num`
unsafe fn hull_check(l: &mut Line, nodes: *const mclipnode_s, planes: *const mplane_s, mut num: c_int, mut p1f: f64, p2f: f64, mut p1: [f64; 3], p2: [f64; 3]) -> State {
    // the plane before this part of the line, and is the line coming from behind it
    let mut behind: Option<(*const mplane_s, bool)> = None;
    let state = loop {
        if num < 0 {
            break hull_leaf(l, num);
        }
        let node = &*nodes.add(num as usize);
        let plane = planes.add(node.planenum as usize);
        let (t1, t2) = distances(plane, &p1, &p2);
        let (p1side, p2side) = (t1 < 0.0, t2 < 0.0);
        if p1side == p2side {
            num = node.children[p1side as usize];
            continue;
        }
        // find where the line crosses the plane, with the original line for best accuracy
        let (t1, t2) = distances(plane, &l.start, &l.end);
        let midf = bound(p1f, t1 / (t1 - t2), p2f);
        let mid = l.at(midf);
        // near side first; if it is not empty, that's the result
        let near = hull_check(l, nodes, planes, node.children[p1side as usize], p1f, midf, p1, mid);
        if near != State::Empty && (!l.trace.allsolid || l.settings.traceoutofsolid == 0) {
            break near;
        }
        num = node.children[p2side as usize];
        (p1f, p1) = (midf, mid);
        behind = Some((plane, p1side));
    };
    match (state, behind) {
        // front is air and back is solid, this is the impact point
        (State::Solid, Some((plane, flip))) => {
            let (normal, dist) = normal_dist(plane);
            l.trace.plane.__bindgen_anon_1.dist = if flip { -dist } else { dist };
            l.trace.plane.__bindgen_anon_1.normal = if flip { normal.map(|n| -n) } else { normal };
            l.impact();
            State::Done
        }
        _ => state,
    }
}

unsafe fn hull_leaf(l: &mut Line, native: c_int) -> State {
    let contents = contents_from_native(native);
    l.passes(contents);
    let s = l.settings;
    let texture = if contents & SOLID != 0 {
        s.solid
    } else if contents & SKY != 0 {
        s.sky
    } else if contents & LAVA != 0 {
        s.lava
    } else if contents & SLIME != 0 {
        s.slime
    } else {
        s.water
    };
    l.trace.hittexture = texture;
    l.trace.hitq3surfaceflags = (*texture).surfaceflags;
    l.trace.hitsupercontents = contents;
    l.stops(contents)
}

/// the native contents of a point in a hull
#[inline(always)]
unsafe fn hull_contents(hull: *const hull_s, point: &[f32; 3]) -> c_int {
    let (nodes, planes) = ((*hull).clipnodes, (*hull).planes);
    let mut num = (*hull).firstclipnode;
    while num >= 0 {
        let node = &*nodes.add(num as usize);
        num = node.children[side_of(planes.add(node.planenum as usize), point)];
    }
    num
}

/// Mod_Q1BSP_RecursiveHullCheckPoint
unsafe fn hull_check_point(trace: &mut trace_t, hull: *const hull_s, point: &[f32; 3]) {
    let contents = contents_from_native(hull_contents(hull, point));
    trace.startsupercontents |= contents;
    trace.inwater |= contents & LIQUIDS != 0;
    trace.inopen |= contents == 0;
    let solid = contents & trace.hitsupercontentsmask != 0;
    (trace.allsolid, trace.startsolid) = (solid, solid);
}

/// a trace that has hit nothing yet
unsafe fn begin<'a>(trace: *mut trace_t, masks: [c_int; 3]) -> &'a mut trace_t {
    write_bytes(trace, 0, 1);
    let t = &mut *trace;
    [t.hitsupercontentsmask, t.skipsupercontentsmask, t.skipmaterialflagsmask] = masks;
    t.fraction = 1.0;
    t.allsolid = true;
    t
}

/// traces from `start` to `end` in a hull
unsafe fn trace_hull(settings: &Settings, trace: &mut trace_t, hull: *const hull_s, start: [f64; 3], end: [f64; 3]) {
    let dist: [f64; 3] = core::array::from_fn(|i| end[i] - start[i]);
    if dist[0] * dist[0] + dist[1] * dist[1] + dist[2] * dist[2] != 0.0 {
        let mut line = Line { trace, settings, start, end, dist };
        hull_check(&mut line, (*hull).clipnodes, (*hull).planes, (*hull).firstclipnode, 0.0, 1.0, start, end);
    } else {
        hull_check_point(trace, hull, &start.map(|x| x as f32));
    }
}

/// Mod_Q1BSP_TracePoint. It doesn't store or use the masks, so it never reports a solid start; the game code of
/// existing maps lives with that.
///
/// # Safety
/// `model` is a loaded map, `trace` and `start` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_tracepoint(model: *const model_t, trace: *mut trace_t, start: *const vec3_t) {
    hull_check_point(begin(trace, [0; 3]), &raw const (*model).brushq1.hulls[0], &*start);
}

/// Mod_Q1BSP_TraceLine
///
/// # Safety
/// As xrs_q1bsp_tracepoint, and `settings` and `end` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_traceline(model: *const model_t, settings: *const Settings, trace: *mut trace_t, start: *const vec3_t, end: *const vec3_t, hit: c_int, skip: c_int, skipmaterial: c_int) {
    let (start, end) = (&*start, &*end);
    if start == end {
        return xrs_q1bsp_tracepoint(model, trace, start);
    }
    // sometimes we want to trace against polygons so we can report the texture that was hit rather than merely the
    // contents, but one of negke's maps breaks with it, so it's a setting
    if (*settings).reporttexture != 0 {
        return xrs_q1bsp_tracesurfaces(model, settings, trace, start, end, hit, skip, skipmaterial);
    }
    let trace = begin(trace, [hit, skip, skipmaterial]);
    trace_hull(&*settings, trace, &raw const (*model).brushq1.hulls[0], start.map(f64::from), end.map(f64::from));
}

/// Mod_Q1BSP_TraceBox: the box counts as the size of the hull that fits best
///
/// # Safety
/// As xrs_q1bsp_traceline, and `boxmins` and `boxmaxs` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_tracebox(
    model: *const model_t, settings: *const Settings, trace: *mut trace_t, start: *const vec3_t, boxmins: *const vec3_t, boxmaxs: *const vec3_t, end: *const vec3_t, hit: c_int, skip: c_int,
    skipmaterial: c_int,
) {
    let (start, end, mins, maxs) = (&*start, &*end, &*boxmins, &*boxmaxs);
    if mins == maxs {
        return xrs_q1bsp_traceline(model, settings, trace, start, end, hit, skip, skipmaterial);
    }
    let trace = begin(trace, [hit, skip, skipmaterial]);
    // the C stores the size in doubles, and compares with the double 32.1. That's a minor tolerance for the float
    // errors from the box being transformed around.
    let (width, height) = ((maxs[0] - mins[0]) as f64, (maxs[2] - mins[2]) as f64);
    let hull = if width < (*settings).zerohull as f64 {
        0
    } else if width < 32.1 {
        // in Half-Life there are two, for standing and crouching
        if (*model).brush.ishlbsp && height < 54.0 { 3 } else { 1 }
    } else {
        2
    };
    let hull = &raw const (*model).brushq1.hulls[hull];
    let clip = (*hull).clip_mins;
    let corner = |p: &[f32; 3]| core::array::from_fn(|i| (p[i] + mins[i] - clip[i]) as f64);
    trace_hull(&*settings, trace, hull, corner(start), corner(end));
}

/// Mod_Q1BSP_PointSuperContents
///
/// # Safety
/// `model` is a loaded map, `point` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_pointsupercontents(model: *const model_t, point: *const vec3_t) -> c_int {
    contents_from_native(hull_contents(&raw const (*model).brushq1.hulls[0], &*point))
}

/// Mod_Q1BSP_TraceLineAgainstSurfacesFindTextureOnNode: does the line hit a polygon on the plane of `node`, at `mid`
unsafe fn hits_surface(l: &mut Line, model: *const model_t, node: *const mnode_s, mid: &[f64; 3]) -> bool {
    let p = mid.map(|x| x as f32);
    let mesh = &raw const (*model).surfmesh;
    let vertex = |i: c_int| &*((*mesh).data_vertex3f.add(3 * i as usize) as *const [f32; 3]);
    for i in 0..(*node).numsurfaces as usize {
        let surface = &*(*model).data_surfaces.add((*node).firstsurface as usize + i);
        let Some(texture) = surface.texture.as_ref() else { continue };
        // skip contents we don't care about, what the masks exclude, and what isn't there (the C uses the normal and
        // vertexes of another surface then)
        if l.trace.hitsupercontentsmask & texture.supercontents == 0
            || l.trace.skipsupercontentsmask & texture.supercontents != 0
            || l.trace.skipmaterialflagsmask & texture.currentmaterialflags != 0
            || surface.num_vertices <= 0
        {
            continue;
        }
        // since it is flat, any vertex normal is the normal of the surface
        let normal = *((*mesh).data_normal3f.add(3 * surface.num_firstvertex as usize) as *const [f32; 3]);
        // skip backfaces
        if dot(&normal, &l.dist) > 0.0 {
            continue;
        }
        // see if the point is outside one of the edges
        let mut k = surface.num_vertices - 1;
        let outside = (0..surface.num_vertices).any(|j| {
            let (v0, v1) = (vertex(surface.num_firstvertex + k), vertex(surface.num_firstvertex + j));
            k = j;
            let d = [v0[0] - v1[0], v0[1] - v1[1], v0[2] - v1[2]];
            let edgenormal = [d[1] * normal[2] - d[2] * normal[1], d[2] * normal[0] - d[0] * normal[2], d[0] * normal[1] - d[1] * normal[0]];
            dotf(&edgenormal, &p) > dotf(&edgenormal, v0)
        });
        if outside {
            continue;
        }
        l.trace.plane.__bindgen_anon_1.normal = normal;
        let dist = dotf(&normal, &p);
        l.trace.plane.__bindgen_anon_1.dist = dist;
        // nudged off the surface as in Line::impact, but the C stores these in floats
        let t1 = (dot(&normal, &l.start) - dist as f64) as f32;
        let t2 = (dot(&normal, &l.end) - dist as f64) as f32;
        l.trace.fraction = bound(0.0, ((t1 - l.settings.impactnudge) / (t1 - t2)) as f64, 1.0);
        let frame = texture.currentframe;
        l.trace.hittexture = frame;
        l.trace.hitq3surfaceflags = (*frame).surfaceflags;
        l.trace.hitsupercontents = (*frame).supercontents;
        return true;
    }
    false
}

/// Mod_Q1BSP_TraceLineAgainstSurfacesRecursiveBSPNode
unsafe fn surface_check(l: &mut Line, model: *const model_t, mut node: *const mnode_s, p1: &[f64; 3], p2: &[f64; 3]) -> State {
    while !(*node).plane.is_null() {
        let plane = (*node).plane;
        let (t1, t2) = distances(plane, p1, p2);
        // (not the same as comparing sides if there are NaNs)
        let side = if t1 < 0.0 {
            if t2 < 0.0 {
                node = (*node).children[1];
                continue;
            }
            1
        } else {
            if t2 >= 0.0 {
                node = (*node).children[0];
                continue;
            }
            0
        };
        // the original line has the most accuracy
        let (t1, t2) = distances(plane, &l.start, &l.end);
        let mid = l.at(t1 / (t1 - t2));
        // near side first, then the surfaces on the node, then the far side
        if surface_check(l, model, (*node).children[side], p1, &mid) == State::Done || hits_surface(l, model, node, &mid) {
            return State::Done;
        }
        return surface_check(l, model, (*node).children[side ^ 1], &mid, p2);
    }
    let contents = contents_from_native((*(node as *const mleaf_s)).contents);
    l.passes(contents);
    l.stops(contents)
}

/// Mod_Q1BSP_TraceLineAgainstSurfaces: a line against the polygons of the map
///
/// # Safety
/// As xrs_q1bsp_traceline.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_tracesurfaces(model: *const model_t, settings: *const Settings, trace: *mut trace_t, start: *const vec3_t, end: *const vec3_t, hit: c_int, skip: c_int, skipmaterial: c_int) {
    let (start, end) = ((*start).map(f64::from), (*end).map(f64::from));
    let trace = begin(trace, [hit, skip, skipmaterial]);
    let mut line = Line { trace, settings: &*settings, start, end, dist: core::array::from_fn(|i| end[i] - start[i]) };
    let root = (*model).brush.data_nodes.offset((*model).brushq1.hulls[0].firstclipnode as isize);
    surface_check(&mut line, model, root, &start, &end);
    line.trace.endpos = line.at(line.trace.fraction);
}
