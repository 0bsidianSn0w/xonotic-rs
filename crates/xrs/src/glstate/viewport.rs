// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_backend.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The view and projection matrices of a viewport (R_Viewport_*).

use core::ffi::c_int;

use crate::matrix::Matrix4x4;
use crate::v4::V4;

/// `r_viewport_t`
#[repr(C)]
pub struct Viewport {
    /// from camera to world
    cameramatrix: Matrix4x4,
    /// from world to view space
    viewmatrix: Matrix4x4,
    projectmatrix: Matrix4x4,
    x: c_int,
    y: c_int,
    z: c_int,
    width: c_int,
    height: c_int,
    depth: c_int,
    /// R_VIEWPORTTYPE_*
    kind: c_int,
    screentodepth: [f32; 2],
}

const ORTHO: c_int = 0;
const PERSPECTIVE: c_int = 1;
const PERSPECTIVE_INFINITEFARCLIP: c_int = 2;
const PERSPECTIVECUBESIDE: c_int = 3;

/// `Matrix4x4_Transform4`
fn transform4(m: &Matrix4x4, v: [f32; 4]) -> [f32; 4] {
    m.m.map(|r| v[0] * r[0] + v[1] * r[1] + v[2] * r[2] + v[3] * r[3])
}

/// `Matrix4x4_Transform3x3`
fn transform3x3(m: &Matrix4x4, v: [f32; 3]) -> [f32; 3] {
    core::array::from_fn(|i| v[0] * m.m[i][0] + v[1] * m.m[i][1] + v[2] * m.m[i][2])
}

/// `Matrix4x4_Concat`
fn concat(a: &Matrix4x4, b: &Matrix4x4) -> Matrix4x4 {
    let b = b.m.map(V4::new);
    Matrix4x4 { m: a.m.map(|r| (V4::splat(r[0]) * b[0] + V4::splat(r[1]) * b[1] + V4::splat(r[2]) * b[2] + V4::splat(r[3]) * b[3]).array()) }
}

/// `Matrix4x4_FromArrayFloatGL`
fn from_gl(a: &[f32; 16]) -> Matrix4x4 {
    Matrix4x4 { m: core::array::from_fn(|r| core::array::from_fn(|c| a[c * 4 + r])) }
}

/// `Matrix4x4_Invert_Full`; of a singular matrix, the adjoint
pub(crate) fn invert_full(m: &Matrix4x4) -> Matrix4x4 {
    let [[m00, m01, m02, m03], [m10, m11, m12, m13], [m20, m21, m22, m23], [m30, m31, m32, m33]] = m.m;
    let mut o = [
        [
            m11 * (m22 * m33 - m23 * m32) - m21 * (m12 * m33 - m13 * m32) + m31 * (m12 * m23 - m13 * m22),
            -(m01 * (m22 * m33 - m23 * m32) - m21 * (m02 * m33 - m03 * m32) + m31 * (m02 * m23 - m03 * m22)),
            m01 * (m12 * m33 - m13 * m32) - m11 * (m02 * m33 - m03 * m32) + m31 * (m02 * m13 - m03 * m12),
            -(m01 * (m12 * m23 - m13 * m22) - m11 * (m02 * m23 - m03 * m22) + m21 * (m02 * m13 - m03 * m12)),
        ],
        [
            -(m10 * (m22 * m33 - m23 * m32) - m20 * (m12 * m33 - m13 * m32) + m30 * (m12 * m23 - m13 * m22)),
            m00 * (m22 * m33 - m23 * m32) - m20 * (m02 * m33 - m03 * m32) + m30 * (m02 * m23 - m03 * m22),
            -(m00 * (m12 * m33 - m13 * m32) - m10 * (m02 * m33 - m03 * m32) + m30 * (m02 * m13 - m03 * m12)),
            m00 * (m12 * m23 - m13 * m22) - m10 * (m02 * m23 - m03 * m22) + m20 * (m02 * m13 - m03 * m12),
        ],
        [
            m10 * (m21 * m33 - m23 * m31) - m20 * (m11 * m33 - m13 * m31) + m30 * (m11 * m23 - m13 * m21),
            -(m00 * (m21 * m33 - m23 * m31) - m20 * (m01 * m33 - m03 * m31) + m30 * (m01 * m23 - m03 * m21)),
            m00 * (m11 * m33 - m13 * m31) - m10 * (m01 * m33 - m03 * m31) + m30 * (m01 * m13 - m03 * m11),
            -(m00 * (m11 * m23 - m13 * m21) - m10 * (m01 * m23 - m03 * m21) + m20 * (m01 * m13 - m03 * m11)),
        ],
        [
            -(m10 * (m21 * m32 - m22 * m31) - m20 * (m11 * m32 - m12 * m31) + m30 * (m11 * m22 - m12 * m21)),
            m00 * (m21 * m32 - m22 * m31) - m20 * (m01 * m32 - m02 * m31) + m30 * (m01 * m22 - m02 * m21),
            -(m00 * (m11 * m32 - m12 * m31) - m10 * (m01 * m32 - m02 * m31) + m30 * (m01 * m12 - m02 * m11)),
            m00 * (m11 * m22 - m12 * m21) - m10 * (m01 * m22 - m02 * m21) + m20 * (m01 * m12 - m02 * m11),
        ],
    ];
    let det = m00 * o[0][0] + m10 * o[0][1] + m20 * o[0][2] + m30 * o[0][3];
    if det != 0.0 {
        let det = 1.0 / det;
        for f in o.as_flattened_mut() {
            *f *= det;
        }
    }
    Matrix4x4 { m: o }
}

/// Matrix4x4_CreateRotate(-90, 1, 0, 0) and Matrix4x4_ConcatRotate(90, 0, 0, 1): from the engine's axes (x forward,
/// z up) to GL's (-z forward, y up). With the cosine of the double next to pi / 2, as the C gets it: not quite 0.
const VIEW_AXES: Matrix4x4 = {
    const C: f32 = 6.123233995736766e-17f64 as f32;
    Matrix4x4 { m: [[C, -1.0, 0.0, 0.0], [C, C * C, 1.0, 0.0], [-1.0, -C, C, 0.0], [0.0, 0.0, 0.0, 1.0]] }
};

/// R_Viewport_ApplyNearClipPlaneFloatGL: makes the near plane of projection `m` (column-major) the given one.
/// Inspired by Oblique Depth Projection, http://www.terathon.com/code/oblique.php
fn apply_near_clip_plane(viewmatrix: &Matrix4x4, m: &mut [f32; 16], plane: &[f32; 4]) {
    let normal = [plane[0], plane[1], plane[2]];
    let dist = plane[3];
    let clip = transform3x3(viewmatrix, normal);
    let v4 = viewmatrix.transform(&normal.map(|n| n * -dist));
    let clip3 = -(v4[0] * clip[0] + v4[1] * clip[1] + v4[2] * clip[2]);

    // the clip space corner opposite the clipping plane, (sgn(x), sgn(y), 1, 1), taken back into camera space
    let sign = |f: f32| if f < 0.0 { -1.0f32 } else if f > 0.0 { 1.0 } else { 0.0 };
    let q = [(sign(clip[0]) + m[8]) / m[0], (sign(clip[1]) + m[9]) / m[5], -1.0, (1.0 + m[10]) / m[14]];
    let d = 2.0 / (clip[0] * q[0] + clip[1] * q[1] + clip[2] * q[2] + clip3 * q[3]);

    // replaces the third row
    m[2] = clip[0] * d;
    m[6] = clip[1] * d;
    m[10] = clip[2] * d + 1.0;
    m[14] = clip3 * d;
}

/// What the kinds of viewport have in common, from the projection matrix `m` on.
#[allow(clippy::too_many_arguments)]
fn finish(kind: c_int, camera: &Matrix4x4, rect: [c_int; 4], screentodepth: [f32; 2], axes: Option<&Matrix4x4>, mut m: [f32; 16], nearplane: Option<&[f32; 4]>, flipped: bool) -> Viewport {
    let mut viewmatrix = invert_full(camera);
    if let Some(axes) = axes {
        viewmatrix = concat(axes, &viewmatrix);
    }
    if let Some(plane) = nearplane {
        apply_near_clip_plane(&viewmatrix, &mut m, plane);
    }
    if flipped {
        for i in [0, 4, 8, 12] {
            m[i] = -m[i];
        }
    }
    let [x, y, width, height] = rect;
    Viewport { cameramatrix: *camera, viewmatrix, projectmatrix: from_gl(&m), x, y, z: 0, width, height, depth: 1, kind, screentodepth }
}

fn screen_to_depth(nearclip: f32, farclip: f32) -> [f32; 2] {
    [-farclip / (farclip - nearclip), farclip * nearclip / (farclip - nearclip)]
}

/// R_Viewport_TransformToScreen
///
/// # Safety
/// All valid; `out` holds 4 floats and may be `input`.
#[no_mangle]
pub unsafe extern "C" fn xrs_viewport_transformtoscreen(v: *const Viewport, input: *const [f32; 4], out: *mut [f32; 4]) {
    let v = &*v;
    let o = transform4(&v.projectmatrix, transform4(&v.viewmatrix, *input));
    let iw = 1.0 / o[3];
    let axis = |base: c_int, f: f32, size: c_int| base as f32 + (f * iw + 1.0) * size as f32 * 0.5;
    *out = [axis(v.x, o[0], v.width), axis(v.y, o[1], v.height), axis(v.z, o[2], v.depth), o[3]];
}

/// R_Viewport_InitOrtho
///
/// # Safety
/// `v` and `camera` are valid; `nearplane` is NULL or a plane.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_viewport_initortho(v: *mut Viewport, camera: *const Matrix4x4, x: c_int, y: c_int, width: c_int, height: c_int, x1: f32, y1: f32, x2: f32, y2: f32, nearclip: f32, farclip: f32, nearplane: *const [f32; 4]) {
    let (left, right, bottom, top) = (x1, x2, y2, y1);
    let mut m = [0.0; 16];
    m[0] = 2.0 / (right - left);
    m[5] = 2.0 / (top - bottom);
    m[10] = -2.0 / (farclip - nearclip);
    m[12] = -(right + left) / (right - left);
    m[13] = -(top + bottom) / (top - bottom);
    m[14] = -(farclip + nearclip) / (farclip - nearclip);
    m[15] = 1.0;
    *v = finish(ORTHO, &*camera, [x, y, width, height], screen_to_depth(nearclip, farclip), None, m, nearplane.as_ref(), false);
}

/// R_Viewport_InitOrtho3D
///
/// # Safety
/// `v` and `camera` are valid; `nearplane` is NULL or a plane.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_viewport_initortho3d(v: *mut Viewport, camera: *const Matrix4x4, x: c_int, y: c_int, width: c_int, height: c_int, frustumx: f32, frustumy: f32, nearclip: f32, farclip: f32, nearplane: *const [f32; 4], flipped: bool) {
    let mut m = [0.0; 16];
    m[0] = 1.0 / frustumx;
    m[5] = 1.0 / frustumy;
    m[10] = -2.0 / (farclip - nearclip);
    m[14] = -(farclip + nearclip) / (farclip - nearclip);
    m[15] = 1.0;
    *v = finish(PERSPECTIVE, &*camera, [x, y, width, height], screen_to_depth(nearclip, farclip), Some(&VIEW_AXES), m, nearplane.as_ref(), flipped);
}

/// the depth terms of a perspective projection
fn perspective(m0: f32, m5: f32, nearclip: f32, farclip: f32) -> [f32; 16] {
    let mut m = [0.0; 16];
    m[0] = m0;
    m[5] = m5;
    m[10] = -(farclip + nearclip) / (farclip - nearclip);
    m[11] = -1.0;
    m[14] = -2.0 * nearclip * farclip / (farclip - nearclip);
    m
}

/// R_Viewport_InitPerspective
///
/// # Safety
/// `v` and `camera` are valid; `nearplane` is NULL or a plane.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_viewport_initperspective(v: *mut Viewport, camera: *const Matrix4x4, x: c_int, y: c_int, width: c_int, height: c_int, frustumx: f32, frustumy: f32, nearclip: f32, farclip: f32, nearplane: *const [f32; 4], flipped: bool) {
    let m = perspective(1.0 / frustumx, 1.0 / frustumy, nearclip, farclip);
    *v = finish(PERSPECTIVE, &*camera, [x, y, width, height], screen_to_depth(nearclip, farclip), Some(&VIEW_AXES), m, nearplane.as_ref(), flipped);
}

/// R_Viewport_InitPerspectiveInfinite
///
/// # Safety
/// `v` and `camera` are valid; `nearplane` is NULL or a plane.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_viewport_initperspectiveinfinite(v: *mut Viewport, camera: *const Matrix4x4, x: c_int, y: c_int, width: c_int, height: c_int, frustumx: f32, frustumy: f32, nearclip: f32, nearplane: *const [f32; 4], flipped: bool) {
    let nudge = (1.0f64 - 1.0 / (1 << 23) as f64) as f32;
    let mut m = [0.0; 16];
    m[0] = 1.0 / frustumx;
    m[5] = 1.0 / frustumy;
    m[10] = -nudge;
    m[11] = -1.0;
    m[14] = -2.0 * nearclip * nudge;
    let screentodepth = [((m[10] + 1.0) as f64 * 0.5 - 1.0) as f32, (m[14] as f64 * -0.5) as f32];
    *v = finish(PERSPECTIVE_INFINITEFARCLIP, &*camera, [x, y, width, height], screentodepth, Some(&VIEW_AXES), m, nearplane.as_ref(), flipped);
}

/// R_Viewport_InitCubeSideView, with the side's matrix of cubeviewmatrix
///
/// # Safety
/// `v`, `camera` and `side` are valid; `nearplane` is NULL or a plane.
#[no_mangle]
pub unsafe extern "C" fn xrs_viewport_initcubesideview(v: *mut Viewport, camera: *const Matrix4x4, side: *const [f32; 16], size: c_int, nearclip: f32, farclip: f32, nearplane: *const [f32; 4]) {
    let m = perspective(1.0, 1.0, nearclip, farclip);
    *v = finish(PERSPECTIVECUBESIDE, &*camera, [0, 0, size, size], [0.0; 2], Some(&from_gl(&*side)), m, nearplane.as_ref(), false);
}

/// R_Viewport_InitRectSideView, with the side's matrix of rectviewmatrix, for the size by size square at `x`, `y`
///
/// # Safety
/// `v`, `camera` and `side` are valid; `nearplane` is NULL or a plane.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_viewport_initrectsideview(v: *mut Viewport, camera: *const Matrix4x4, side: *const [f32; 16], x: c_int, y: c_int, size: c_int, border: c_int, nearclip: f32, farclip: f32, nearplane: *const [f32; 4]) {
    let scale = (size as f32 - border as f32) / size as f32;
    let m = perspective(scale, scale, nearclip, farclip);
    *v = finish(PERSPECTIVECUBESIDE, &*camera, [x, y, size, size], [0.0; 2], Some(&from_gl(&*side)), m, nearplane.as_ref(), false);
}
