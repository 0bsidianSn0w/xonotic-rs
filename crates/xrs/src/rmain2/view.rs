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

//! The view of a pass: its viewport and clip plane, its vectors, room for what it sees, and the textures it is
//! rendered to.

use super::env::{count, int, stat, value, Env, Target, ViewCache};
use crate::glstate::invert_full;
use crate::shadow::{dot, record, records};
use crate::sys::rtexture_t;
use core::ffi::{c_int, c_uchar, c_void};
use core::ptr::{null, null_mut};

/// `R_SetupView`: the viewport for `r_refdef.view`
///
/// # Safety
/// `env` as the engine sets it up, this goes for all functions here.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_setupview(env: *const Env, allowwaterclippingplane: bool, fbo: c_int, x: c_int, y: c_int, width: c_int, height: c_int) {
    let env = &*env;
    let view = &mut *env.view;
    let plane: [f32; 4];
    let mut clipplane = null();
    if view.useclipplane && allowwaterclippingplane {
        let (p, bias) = (&view.clipplane, value(env.r_water_clippingplanebias));
        // a bit further away, to have no gap between the water and what it shows, unless the viewer is that close
        let near = dot(&view.origin, &p.normal) < p.dist + bias;
        plane = [p.normal[0], p.normal[1], p.normal[2], -(if near { p.dist } else { p.dist - bias })];
        clipplane = plane.as_ptr();
    }
    // OpenGL counts from the bottom, the view from the top, unless it is rendered to a texture
    let y = if fbo != 0 { y } else { (*env.modeheight).wrapping_sub(height).wrapping_sub(y) };

    let matrix = &raw const view.view.matrix;
    let viewport = &raw mut view.view.viewport;
    let (near, far) = (*env.nearclip as f32, *env.farclip as f32);
    if view.useperspective == 0 {
        (env.ortho3d)(viewport, matrix, x, y, width, height, view.ortho_x, view.ortho_y, -*env.farclip as f32, far, clipplane);
    } else if *env.stencil && int(env.r_useinfinitefarclip) != 0 {
        (env.infinite)(viewport, matrix, x, y, width, height, view.frustum_x, view.frustum_y, near, clipplane);
    } else {
        (env.perspective)(viewport, matrix, x, y, width, height, view.frustum_x, view.frustum_y, near, far, clipplane);
    }
    (env.settargets)(fbo);
    (env.setviewport)(viewport);
}

/// `R_RenderView_UpdateViewVectors`: the origin and directions of `r_refdef.view.matrix`, and its inverse
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_viewvectors(env: *const Env) {
    let view = &mut *(*env).view;
    let m = view.matrix.m;
    let column = |c: usize| [m[0][c], m[1][c], m[2][c]];
    view.forward = column(0);
    view.left = column(1);
    view.up = column(2);
    view.origin = column(3);
    view.right = view.left.map(|x| -x);
    // for tracking sprites
    view.inverse_matrix = invert_full(&view.matrix);
}

/// `R_Main_ResizeViewCache`: makes room for flags of all entities, and all leafs and surfaces of the world
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_resizeviewcache(env: *const Env) {
    let env = &*env;
    let cache: &mut ViewCache = &mut *env.viewcache;
    let resize = |flags: &mut *mut c_uchar, n: c_int| {
        if !flags.is_null() {
            (env.free)(*flags as *mut c_void);
        }
        *flags = (env.alloc)(n as usize) as *mut c_uchar;
    };
    let entities = *env.numentities;
    let (leafs, surfaces) = (*(*env.material).worldmodel).as_ref().map_or((1, 1), |w| (w.brush.num_leafs, w.num_surfaces));
    if cache.maxentities < entities {
        cache.maxentities = entities;
        resize(&mut cache.entityvisible, entities);
    }
    if cache.world_numleafs != leafs {
        cache.world_numleafs = leafs;
        resize(&mut cache.world_leafvisible, leafs);
    }
    if cache.world_numsurfaces != surfaces {
        cache.world_numsurfaces = surfaces;
        resize(&mut cache.world_surfacevisible, surfaces);
    }
}

/// `R_CalcTexCoordsForView`: the corners of a part of a texture, in the order of r_screenvertex3f
pub(super) fn texcoords(x: f32, y: f32, w: f32, h: f32, tw: f32, th: f32) -> [f32; 8] {
    let (iw, ih) = (1.0 / tw, 1.0 / th);
    let (x1, x2) = (x * iw, (x + w) * iw);
    let (y1, y2) = ((th - y) * ih, (th - y - h) * ih);
    [x1, y1, x2, y1, x2, y2, x1, y2]
}

/// what a render target must be like
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Kind {
    pub size: [c_int; 2],
    pub depth: c_int,
    pub color: [c_int; 4],
}

/// `R_RenderTarget_Get`: a render target of this kind that this frame hasn't used yet, a new one if there is none
pub(super) unsafe fn target(env: &Env, kind: Kind, depthisrenderbuffer: bool) -> *mut Target {
    let targets = &raw mut (*env.fb).rendertargets;
    let now = *env.realtime;
    let is = |t: &Target| t.lastusetime != now && t.width == kind.size[0] && t.height == kind.size[1] && t.depthtextype == kind.depth && t.colortextype == kind.color;
    let found = records::<Target>(&*targets).map(|(_, t)| t).find(|&t| is(&*t));
    let t = found.unwrap_or_else(|| {
        let number = (env.indexrange)(targets);
        let t = (env.allocrecord)(targets) as *mut Target;
        [(*t).width, (*t).height] = kind.size;
        (*t).colortextype = kind.color;
        (*t).depthtextype = kind.depth;
        (*t).depthisrenderbuffer = depthisrenderbuffer;
        (env.maketextures)(t, number as u32);
        t
    });
    let (w, h) = ((*t).width, (*t).height);
    count(env, stat::RENDERTARGETS_USED, 1);
    count(env, stat::RENDERTARGETS_PIXELS, w.wrapping_mul(h));
    (*t).lastusetime = now;
    let (w, h) = (w as f32, h as f32);
    (*t).texcoord2f = texcoords(0.0, 0.0, w, h, w, h);
    t
}

/// # Safety
/// As above.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_frame_target(env: *const Env, width: c_int, height: c_int, depth: c_int, depthisrenderbuffer: bool, color0: c_int, color1: c_int, color2: c_int, color3: c_int) -> *mut Target {
    target(&*env, Kind { size: [width, height], depth, color: [color0, color1, color2, color3] }, depthisrenderbuffer)
}

/// `R_RenderTarget_FreeUnused`: frees those that were not used for a while. This is after the frame was rendered, so
/// the ones it used stay, however long it took.
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_freetargets(env: *const Env, force: bool) {
    let env = &*env;
    let targets = &raw mut (*env.fb).rendertargets;
    for i in 0..(env.indexrange)(targets) {
        let Some(t) = record::<Target>(&*targets, i) else { continue };
        if !(*env.realtime - (*t).lastusetime > 0.2 || force) {
            continue;
        }
        if (*t).fbo != 0 {
            (env.destroyfbo)((*t).fbo);
        }
        let free = |t: *mut rtexture_t| {
            if t != null_mut() {
                (env.freetexture)(t);
            }
        };
        (*t).colortexture.into_iter().for_each(free);
        free((*t).depthtexture);
        (env.freerecord)(targets, t as *mut c_void);
    }
}
