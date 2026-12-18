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

//! The trace front-ends (replace Collision_ClipTo*, Collision_ClipLineTo*, Collision_ClipPointTo* and
//! Collision_CombineTraces in engine/collision.c): extend the trace, move it into the entity's space, call the
//! model's own trace function (through its C function pointer), undo both. Exact ports.

use crate::collision::*;
use crate::matrix::Matrix4x4;
use crate::sys::{colboxbrushf_s, frameblend_s, model_t, skeleton_s, trace_t};
use std::ptr::null;

#[inline]
unsafe fn v3<'a>(p: *const f32) -> &'a [f32; 3] {
    &*(p as *const [f32; 3])
}

/// the trace's plane through `matrix` (Matrix4x4_TransformPositivePlane on plane.normal_and_dist)
#[inline]
unsafe fn transform_plane(trace: &mut trace_t, matrix: &Matrix4x4) {
    let p = trace.plane.normal_and_dist;
    trace.plane.normal_and_dist = matrix.transform_positive_plane(p[0], p[1], p[2], p[3]);
}

static ORIGIN: [f32; 3] = [0.0; 3];

/// `Collision_ClipToGenericEntity`
///
/// # Safety
/// As the C: valid trace, matrices and vectors; model NULL or loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_clip_to_generic_entity(
    trace: *mut trace_t,
    model: *mut model_t,
    frameblend: *const frameblend_s,
    skeleton: *const skeleton_s,
    bodymins: *const f32,
    bodymaxs: *const f32,
    bodysupercontents: i32,
    matrix: *const Matrix4x4,
    inversematrix: *const Matrix4x4,
    tstart: *const f32,
    mins: *const f32,
    maxs: *const f32,
    tend: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
    extend: f32,
    impactnudge: f32,
) {
    let mut x: ExtendTraceInfo = std::mem::zeroed();
    xrs_collision_clipextend_prepare(&mut x, trace, tstart, tend, extend);
    let inv = &*inversematrix;
    let st = inv.transform(&x.extendstart);
    let et = inv.transform(&x.extendend);
    match model.as_mut().and_then(|m| m.TraceBox.map(|f| (m, f))) {
        Some((m, tracebox)) => {
            let im = &inv.m;
            let rotated = im[0][1] != 0.0 || im[0][2] != 0.0 || im[1][0] != 0.0 || im[1][2] != 0.0 || im[2][0] != 0.0 || im[2][1] != 0.0;
            match m.TraceBrush {
                Some(tracebrush) if rotated => {
                    // a rotated SOLID_BSP entity: trace a brush made in the entity's space
                    let mut bs: colboxbrushf_s = std::mem::zeroed();
                    let mut be: colboxbrushf_s = std::mem::zeroed();
                    xrs_collision_brushforbox(&mut bs, mins, maxs, 0, 0, null());
                    xrs_collision_brushforbox(&mut be, mins, maxs, 0, 0, null());
                    xrs_collision_translatebrush(x.extendstart.as_ptr(), &mut bs.brush);
                    xrs_collision_translatebrush(x.extendend.as_ptr(), &mut be.brush);
                    xrs_collision_transformbrush(inv, &mut bs.brush);
                    xrs_collision_transformbrush(inv, &mut be.brush);
                    tracebrush(m, frameblend, skeleton, trace, &mut bs.brush, &mut be.brush, hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask);
                }
                _ => tracebox(m, frameblend, skeleton, trace, st.as_ptr(), mins, maxs, et.as_ptr(), hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask),
            }
        }
        None => xrs_collision_cliptrace_box(
            trace, bodymins, bodymaxs, st.as_ptr(), mins, maxs, et.as_ptr(),
            hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask, bodysupercontents, 0, null(), impactnudge,
        ),
    }
    xrs_collision_clipextend_finish(&x);
    transform_plane(&mut *trace, &*matrix);
}

/// `Collision_ClipToWorld` (the world is never rotated: always TraceBox)
///
/// # Safety
/// As the C.
#[no_mangle]
pub unsafe extern "C" fn xrs_clip_to_world(
    trace: *mut trace_t,
    model: *mut model_t,
    tstart: *const f32,
    mins: *const f32,
    maxs: *const f32,
    tend: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
    extend: f32,
) {
    let mut x: ExtendTraceInfo = std::mem::zeroed();
    xrs_collision_clipextend_prepare(&mut x, trace, tstart, tend, extend);
    if let Some(m) = model.as_mut() {
        if let Some(tracebox) = m.TraceBox {
            tracebox(m, null(), null(), trace, x.extendstart.as_ptr(), mins, maxs, x.extendend.as_ptr(), hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask);
        }
    }
    xrs_collision_clipextend_finish(&x);
}

/// `Collision_ClipLineToGenericEntity`
///
/// # Safety
/// As the C.
#[no_mangle]
pub unsafe extern "C" fn xrs_clip_line_to_generic_entity(
    trace: *mut trace_t,
    model: *mut model_t,
    frameblend: *const frameblend_s,
    skeleton: *const skeleton_s,
    bodymins: *const f32,
    bodymaxs: *const f32,
    bodysupercontents: i32,
    matrix: *const Matrix4x4,
    inversematrix: *const Matrix4x4,
    tstart: *const f32,
    tend: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
    extend: f32,
    hitsurfaces: bool,
    impactnudge: f32,
) {
    let mut x: ExtendTraceInfo = std::mem::zeroed();
    xrs_collision_clipextend_prepare(&mut x, trace, tstart, tend, extend);
    let inv = &*inversematrix;
    let st = inv.transform(&x.extendstart);
    let et = inv.transform(&x.extendend);
    let m = model.as_mut();
    let surfaces = m.as_ref().and_then(|m| m.TraceLineAgainstSurfaces).filter(|_| hitsurfaces);
    let line = m.as_ref().and_then(|m| m.TraceLine);
    if let Some(f) = surfaces {
        f(model, frameblend, skeleton, trace, st.as_ptr(), et.as_ptr(), hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask);
    } else if let Some(f) = line {
        f(model, frameblend, skeleton, trace, st.as_ptr(), et.as_ptr(), hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask);
    } else {
        xrs_collision_cliptrace_box(
            trace, bodymins, bodymaxs, st.as_ptr(), ORIGIN.as_ptr(), ORIGIN.as_ptr(), et.as_ptr(),
            hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask, bodysupercontents, 0, null(), impactnudge,
        );
    }
    xrs_collision_clipextend_finish(&x);
    transform_plane(&mut *trace, &*matrix);
}

/// `Collision_ClipLineToWorld`
///
/// # Safety
/// As the C.
#[no_mangle]
pub unsafe extern "C" fn xrs_clip_line_to_world(
    trace: *mut trace_t,
    model: *mut model_t,
    tstart: *const f32,
    tend: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
    extend: f32,
    hitsurfaces: bool,
) {
    let mut x: ExtendTraceInfo = std::mem::zeroed();
    xrs_collision_clipextend_prepare(&mut x, trace, tstart, tend, extend);
    if let Some(m) = model.as_ref() {
        let f = if hitsurfaces && m.TraceLineAgainstSurfaces.is_some() { m.TraceLineAgainstSurfaces } else { m.TraceLine };
        if let Some(f) = f {
            f(model, null(), null(), trace, x.extendstart.as_ptr(), x.extendend.as_ptr(), hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask);
        }
    }
    xrs_collision_clipextend_finish(&x);
}

/// `Collision_ClipPointToGenericEntity`
///
/// # Safety
/// As the C.
#[no_mangle]
pub unsafe extern "C" fn xrs_clip_point_to_generic_entity(
    trace: *mut trace_t,
    model: *mut model_t,
    _frameblend: *const frameblend_s,
    _skeleton: *const skeleton_s,
    bodymins: *const f32,
    bodymaxs: *const f32,
    bodysupercontents: i32,
    matrix: *const Matrix4x4,
    inversematrix: *const Matrix4x4,
    start: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
) {
    std::ptr::write_bytes(trace, 0, 1);
    (*trace).fraction = 1.0;
    let st = (*inversematrix).transform(v3(start));
    match model.as_ref().and_then(|m| m.TracePoint) {
        Some(f) => f(model, null(), null(), trace, st.as_ptr(), hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask),
        None => xrs_collision_cliptrace_point(trace, bodymins, bodymaxs, st.as_ptr(), hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask, bodysupercontents),
    }
    let s = v3(start);
    (*trace).endpos = [s[0] as f64, s[1] as f64, s[2] as f64];
    transform_plane(&mut *trace, &*matrix);
}

/// `Collision_ClipPointToWorld`
///
/// # Safety
/// As the C.
#[no_mangle]
pub unsafe extern "C" fn xrs_clip_point_to_world(
    trace: *mut trace_t,
    model: *mut model_t,
    start: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
) {
    std::ptr::write_bytes(trace, 0, 1);
    (*trace).fraction = 1.0;
    if let Some(f) = model.as_ref().and_then(|m| m.TracePoint) {
        f(model, null(), null(), trace, start, hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask);
    }
    let s = v3(start);
    (*trace).endpos = [s[0] as f64, s[1] as f64, s[2] as f64];
}

/// `Collision_CombineTraces`: merges one entity's trace into the running result of a move.
///
/// # Safety
/// Valid traces.
#[no_mangle]
pub unsafe extern "C" fn xrs_combine_traces(cliptrace: *mut trace_t, trace: *const trace_t, touch: *mut std::ffi::c_void, isbmodel: bool) {
    let c = &mut *cliptrace;
    let t = &*trace;
    if t.allsolid {
        c.allsolid = true;
    }
    if t.startsolid {
        if isbmodel {
            c.bmodelstartsolid = true;
        }
        c.startsolid = true;
        if c.fraction == 1.0 {
            c.ent = touch;
        }
        if c.startdepth > t.startdepth {
            c.startdepth = t.startdepth;
            c.startdepthnormal = t.startdepthnormal;
        }
    }
    if t.inwater {
        c.inwater = true;
    }
    let n = t.plane.normal_and_dist;
    if t.fraction < c.fraction && (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]) > 0.0 {
        c.fraction = t.fraction;
        c.endpos = t.endpos;
        c.plane = t.plane;
        c.ent = touch;
        c.hitsupercontents = t.hitsupercontents;
        c.hitq3surfaceflags = t.hitq3surfaceflags;
        c.hittexture = t.hittexture;
    }
    c.startsupercontents |= t.startsupercontents;
}

