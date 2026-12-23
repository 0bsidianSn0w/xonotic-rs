// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c (R_View_SetFrustum), engine/gl_backend.c (R_ScissorForBBox) and engine/r_shadow.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The view frustum, the deformed frustum that also encloses a light, and screen rectangles of boxes.

use super::simd::{c_int, V4};
use super::*;

/// R_View_SetFrustum: sets the frustum planes and corners from the view matrix, for the part of the viewport inside
/// `scissor` (x, y, width, height; null: all of it).
///
/// # Safety
/// `view` valid and not aliased, `scissor` null or 4 ints.
#[no_mangle]
pub unsafe extern "C" fn xrs_view_setfrustum(view: *mut View, scissor: *const i32, nearclip: f64, farclip: f64) {
    let scissor = if scissor.is_null() { None } else { Some(&*(scissor as *const [i32; 4])) };
    set_frustum(&mut *view, scissor, nearclip, farclip);
}

fn set_frustum(view: &mut View, scissor: Option<&[i32; 4]>, nearclip: f64, farclip: f64) {
    let (mut fpx, mut fnx, mut fpy, mut fny) = (1.0f64, -1.0f64, 1.0f64, -1.0f64);
    if let Some(s) = scissor {
        let vp = &view.viewport;
        let x = |v: i32| 2.0 * v.wrapping_sub(vp.x) as f64 / vp.width as f64;
        let y = |v: i32| 2.0 * v.wrapping_sub(vp.y) as f64 / vp.height as f64;
        // x is flipped: it points left here
        fpx = 1.0 - x(s[0]);
        fnx = 1.0 - x(s[0].wrapping_add(s[2]));
        fny = -1.0 + y(s[1]);
        fpy = -1.0 + y(s[1].wrapping_add(s[3]));
    }

    // view.forward and friends can't be trusted in reflected scenes
    let column = |c: usize| [view.matrix.m[0][c], view.matrix.m[1][c], view.matrix.m[2][c]];
    let (forward, left, up) = (column(0), column(1), column(2));
    let origin = view.origin;
    let f = &mut view.frustum;

    if view.useperspective != 0 {
        // the corners, which also shape the planes that enclose a light
        let scaled = |f: f64, size: f32, axis: &Vec3| -> [f64; 3] {
            let f = f * 1024.0 * size as f64;
            [f * axis[0] as f64, f * axis[1] as f64, f * axis[2] as f64]
        };
        let side = |f: f64| -> [f64; 3] {
            let x = scaled(f, view.frustum_x, &left);
            [(1024.0 * forward[0]) as f64 + x[0], (1024.0 * forward[1]) as f64 + x[1], (1024.0 * forward[2]) as f64 + x[2]]
        };
        let (xn, xp) = (side(fnx), side(fpx));
        let (yn, yp) = (scaled(fny, view.frustum_y, &up), scaled(fpy, view.frustum_y, &up));
        let corner = |x: &[f64; 3], y: &[f64; 3]| -> Vec3 { [(x[0] + y[0]) as f32, (x[1] + y[1]) as f32, (x[2] + y[2]) as f32] };
        let mut c = [corner(&xn, &yn), corner(&xp, &yn), corner(&xn, &yp), corner(&xp, &yp)];
        // reflected views are left handed: forward cross left is down, so the planes face the wrong way
        let flip = dot(&cross(&forward, &left), &up) < 0.0;
        let normals = [(2, 0), (1, 3), (0, 1), (3, 2)].map(|(a, b): (usize, usize)| {
            let n = cross(&c[a], &c[b]);
            if flip {
                n.map(|v| -v)
            } else {
                n
            }
        });
        // `normalize`, all four at once
        let len = normals.map(|n| dot(&n, &n));
        let inverse = len.map(|l| 1.0 / (l as f64).sqrt());
        for i in 0..4 {
            let il = if len[i] != 0.0 { inverse[i] as f32 } else { len[i] };
            f[i].normal = scale(&normals[i], il);
            f[i].dist = dot(&origin, &f[i].normal);
        }
        for c in &mut c {
            *c = add(c, &origin);
        }
        view.frustumcorner = c;
        f[4].normal = forward;
        f[4].dist = (dot(&origin, &forward) as f64 + nearclip) as f32;
    } else {
        let planes = [(&left, -1.0, view.ortho_x), (&left, 1.0, view.ortho_x), (&up, -1.0, view.ortho_y), (&up, 1.0, view.ortho_y)];
        for (p, (axis, s, size)) in f.iter_mut().zip(planes) {
            p.normal = scale(axis, s);
            p.dist = dot(&origin, &p.normal) - size;
        }
        f[4].normal = scale(&forward, -1.0);
        f[4].dist = (dot(&origin, &f[4].normal) as f64 - farclip) as f32;
    }
    view.numfrustumplanes = 5;
    if view.useclipplane {
        view.numfrustumplanes = 6;
        f[5] = view.clipplane;
    }
    for p in &mut f[..view.numfrustumplanes as usize] {
        p.classify();
    }
}

/// R_Shadow_ComputeShadowCasterCullingPlanes: the planes of a frustum stretched to include the light origin, in
/// `light.cached_frustumplanes`. What is outside can't cast a shadow of this light onto anything visible.
///
/// # Safety
/// Both valid, `light` not aliased.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_casterplanes(light: *mut rtlight_t, view: *const View, trippy: i32) {
    let light = &mut *light;
    // SAFETY: mplane_t and Plane have the same layout (asserted on both sides)
    let out = &mut *(&raw mut light.cached_frustumplanes as *mut [Plane; 5]);
    light.cached_numfrustumplanes = if trippy != 0 { 0 } else { caster_planes(out, &light.shadoworigin, &*view) as i32 };
}

fn caster_planes(out: &mut [Plane; 5], origin: &Vec3, view: &View) -> usize {
    const EPS: f32 = -0.03125;
    let mut n = 0;
    // the 4 sides of the frustum that have the light in front
    for p in &view.frustum[..4] {
        if p.diff(origin) < EPS {
            if view.useperspective == 0 {
                // no culling of off screen lights in ortho views
                return 0;
            }
            continue;
        }
        out[n] = *p;
        n += 1;
    }
    if n == 4 || view.useperspective == 0 {
        return n;
    }
    // The light is off screen: the missing planes go through the view origin, the light origin and a frustum corner,
    // with the other corners in front. 4 planes result if the light is off screen on two axes, else 5.
    let c = &view.frustumcorner;
    let corners: [V4; 3] = core::array::from_fn(|a| V4::new([c[0][a], c[1][a], c[2][a], c[3][a]]));
    for i in 0..4 {
        let mut p = Plane { normal: normalize(&triangle_normal(&view.origin, &c[i], origin)), ..Plane::default() };
        p.dist = dot(&view.origin, &p.normal);
        // how far the corners are in front; turning the plane around negates this exactly
        let d = corners[0] * V4::splat(p.normal[0]) + corners[1] * V4::splat(p.normal[1]) + corners[2] * V4::splat(p.normal[2]) - V4::splat(p.dist);
        let others = 0xf & !(1 << i);
        if d.lt(V4::splat(EPS)).bits() & others != 0 {
            // it may just face the wrong way, otherwise it cuts the frustum
            if V4::splat(-EPS).lt(d).bits() & others != 0 {
                continue;
            }
            p.normal = p.normal.map(|v| -v);
            p.dist *= -1.0;
        }
        p.classify();
        out[n] = p;
        n += 1;
        if n == 5 {
            break;
        }
    }
    n
}

/// the edges of a box whose corner i has the maximum on x, y, z for the bits 1, 2, 4
const BOX_EDGES: [(usize, usize); 12] = [(0, 1), (0, 2), (1, 3), (2, 3), (4, 5), (4, 6), (5, 7), (6, 7), (0, 4), (1, 5), (2, 6), (3, 7)];

/// R_ScissorForBBox: the screen rectangle (x, y, width, height) a box covers, or the whole viewport if the view is
/// inside it. Returns true if the box is not on screen (the rectangle is then the whole viewport).
///
/// # Safety
/// `view` valid, `mins` and `maxs` 3 floats, `scissor` 4 ints.
#[no_mangle]
pub unsafe extern "C" fn xrs_view_scissorforbox(view: *const View, mins: *const Vec3, maxs: *const Vec3, scissor: *mut [i32; 4]) -> bool {
    let view = &*view;
    let vp = &view.viewport;
    let r = box_rect(view, &*mins, &*maxs);
    *scissor = if let Some(Some(r)) = r { r } else { [vp.x, vp.y, vp.width, vp.height] };
    r.is_none()
}

/// None: not on screen, Some(None): all of the viewport
fn box_rect(view: &View, mins: &Vec3, maxs: &Vec3) -> Option<Option<[i32; 4]>> {
    if overlap(&view.origin, &view.origin, mins, maxs) {
        return Some(None);
    }

    // the corners in front of the near plane, and where the edges cross it
    let near = &view.frustum[4];
    let n = near.normal.map(|v| -v);
    let corner: [Vec3; 8] = core::array::from_fn(|i| core::array::from_fn(|a| if i >> a & 1 != 0 { maxs[a] } else { mins[a] }));
    let dist = corner.map(|c| dot(&c, &n) + near.dist);
    let mut vertex = [[0.0f32; 3]; 20];
    let mut num = 0;
    for (c, d) in corner.iter().zip(&dist) {
        if !(*d > 0.0) {
            vertex[num] = *c;
            num += 1;
        }
    }
    if num == 0 {
        return None;
    }
    if num < 8 {
        for (j, k) in BOX_EDGES {
            if (dist[j] > 0.0) != (dist[k] > 0.0) {
                let f = dist[j] / (dist[j] - dist[k]);
                vertex[num] = core::array::from_fn(|a| corner[j][a] + f * (corner[k][a] - corner[j][a]));
                num += 1;
            }
        }
    }

    // R_Viewport_TransformToScreen, x and y of it, and their bounds
    let vp = &view.viewport;
    let columns = |m: &Matrix4x4| -> [V4; 4] { core::array::from_fn(|c| V4::new([m.m[0][c], m.m[1][c], m.m[2][c], m.m[3][c]])) };
    let (viewm, proj) = (columns(&vp.viewmatrix), columns(&vp.projectmatrix));
    let size = V4::new([vp.width as f32, vp.height as f32, 0.0, 0.0]);
    let org = V4::new([vp.x as f32, vp.y as f32, 0.0, 0.0]);
    let screen = |v: &Vec3| {
        let apply = |m: &[V4; 4], v: [V4; 4]| v[0] * m[0] + v[1] * m[1] + v[2] * m[2] + v[3] * m[3];
        let t = apply(&viewm, [v[0], v[1], v[2], 1.0].map(V4::splat)).array();
        let out = apply(&proj, t.map(V4::splat));
        let iw = 1.0 / out.array()[3];
        org + (out * V4::splat(iw) + V4::splat(1.0)) * size * V4::splat(0.5)
    };
    let mut lo = screen(&vertex[0]);
    let mut hi = lo;
    for v in &vertex[1..num] {
        let s = screen(v);
        lo = s.min(lo);
        hi = s.max(hi);
    }

    // whole pixels, clamped to the viewport
    let (lo, hi) = ((lo - V4::splat(1.0)).array(), (hi + V4::splat(1.0)).array());
    let (x1, y1) = (c_int(lo[0]).max(vp.x), c_int(lo[1]).max(vp.y));
    let (x2, y2) = (c_int(hi[0]).min(vp.x.wrapping_add(vp.width)), c_int(hi[1]).min(vp.y.wrapping_add(vp.height)));
    if x2 <= x1 || y2 <= y1 {
        return None;
    }
    Some(Some([x1, y1, x2.wrapping_sub(x1), y2.wrapping_sub(y1)]))
}
