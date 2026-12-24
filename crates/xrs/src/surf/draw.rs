// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rsurf.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Batches of surfaces for the shadow maps and the lighting of a light, and the planes of water surfaces.

use super::env::{sort, stat, Env};
use crate::material::env::{bound, gl, material as mf, render};
use crate::rmain::env::Global;
use crate::rsurf::state::{NEED_ALLOWMULTIDRAW, NEED_VERTEX};
use crate::sys::{entity_render_t, msurface_t};
use crate::v4::prefetch;
use core::ffi::{c_int, c_uchar};
use core::ptr::{null, null_mut};

/// RSURF_MAX_BATCHSURFACES
const BATCH: usize = 8192;
/// How many entries of a surface list to look ahead. The surfaces of a list are far apart in memory.
const AHEAD: usize = 8;
/// MAX_EDICTS
const MAX_EDICTS: c_int = 32768;
/// surfaces that need a render of the scene from another place
const WATERPLANE: c_int = mf::WATERSHADER | mf::REFRACTION | mf::REFLECTION | mf::CAMERA;

/// the surfaces of the current batch; rsurface points at it until the next one
static LIST: Global<[*const msurface_t; BATCH]> = Global::new([null(); BATCH]);

type Vec3 = [f32; 3];

/// `BoxesOverlap`
#[inline(always)]
fn overlap(amins: &Vec3, amaxs: &Vec3, bmins: &Vec3, bmaxs: &Vec3) -> bool {
    (0..3).all(|i| amins[i] <= bmaxs[i] && amaxs[i] >= bmins[i])
}

/// `R_Mod_DrawShadowMap`: draws the surfaces that cast shadows into side `side` of a shadow map.
///
/// # Safety
/// `env` as the engine sets it up; `list` has the numbers of `count` surfaces of the entity's model, `sides` (may be
/// null) has as many bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_surf_drawshadowmap(
    env: *const Env, side: c_int, ent: *const entity_render_t, count: c_int, list: *const c_int, sides: *const c_uchar, lightmins: *const Vec3, lightmaxs: *const Vec3,
) {
    let env = &*env;
    let model = &*(*ent).model;
    let (lightmins, lightmaxs) = (&*lightmins, &*lightmaxs);
    // check the box in modelspace, it was already checked in worldspace
    if !overlap(&model.normalmins, &model.normalmaxs, lightmins, lightmaxs) {
        return;
    }
    (env.framedata_mark)();
    let count = count.max(0) as usize;
    let surface = |i: usize| model.data_surfaces.wrapping_offset(*list.add(i) as isize) as *const msurface_t;
    let onside = |i: usize| sides.is_null() || (*sides.add(i) as c_int) & (1 << side) != 0;
    let batch = LIST.get() as *mut *const msurface_t;
    let s = &raw mut (*env.rsurface).s;
    let mut i = 0;
    while i < count {
        // the first surface of a batch
        let first = i;
        i += 1;
        if !onside(first) {
            continue;
        }
        let firstsurface = &*surface(first);
        let texture = (env.currenttexture)(firstsurface.texture);
        (*s).texture = texture;
        let flags = (*texture).currentmaterialflags;
        if flags & mf::NOSHADOW != 0 || !overlap(lightmins, lightmaxs, &firstsurface.mins, &firstsurface.maxs) {
            continue;
        }
        *batch = firstsurface;
        let mut n = 1;
        let mut triangles = firstsurface.num_triangles;
        // and the following ones with the same texture
        while i < count && n < BATCH {
            if i + AHEAD < count {
                prefetch(surface(i + AHEAD));
            }
            if onside(i) {
                let next = &*surface(i);
                if next.texture != firstsurface.texture {
                    break;
                }
                if overlap(lightmins, lightmaxs, &next.mins, &next.maxs) {
                    triangles = triangles.wrapping_add(next.num_triangles);
                    *batch.add(n) = next;
                    n += 1;
                }
            }
            i += 1;
        }
        env.count(stat::LIGHTS_DYNAMICSHADOWTRIANGLES, triangles);
        env.count(stat::LIGHTS_SHADOWTRIANGLES, triangles);
        (env.cullface)(if flags & mf::NOCULLFACE != 0 { gl::NONE } else { *env.cullface_back });
        (env.prepare)(NEED_VERTEX | NEED_ALLOWMULTIDRAW, n as c_int, batch);
        let vertex3f = (*s).batch.vertex3f;
        (env.prepare_vertex3f)((*s).batchnumvertices, vertex3f.data, vertex3f.buffer, vertex3f.offset);
        (env.drawbatch)();
    }
    (env.framedata_return)();
}

/// where a transparent surface is sorted
unsafe fn sort_center(env: &Env, ent: &entity_render_t, surface: &msurface_t) -> Vec3 {
    let s = &raw const (*env.rsurface).s;
    let (mins, maxs) = (&surface.mins, &surface.maxs);
    let local: Vec3 = if *env.sortsurfacesbynearest != 0 {
        let view = (*s).localvieworigin;
        [0, 1, 2].map(|i| bound(mins[i], view[i], maxs[i]))
    } else {
        [0, 1, 2].map(|i| (mins[i] + maxs[i]) * 0.5)
    };
    let mut center = (*s).matrix.transform(&local);
    if ent.transparent_offset != 0.0 {
        let forward = &*env.view_forward;
        for i in 0..3 {
            center[i] += forward[i] * ent.transparent_offset;
        }
    }
    center
}

/// `R_Mod_DrawLight`: lights the surfaces with rsurface.rtlight, or puts them into the transparent queue.
///
/// # Safety
/// `env` as the engine sets it up; `list` has the numbers of `count` surfaces of the entity's model.
#[no_mangle]
pub unsafe extern "C" fn xrs_surf_drawlight(env: *const Env, ent: *const entity_render_t, count: c_int, list: *const c_int) {
    let env = &*env;
    let surfaces: *const msurface_t = (*(*ent).model).data_surfaces;
    let rsurface = env.rsurface;
    let batch = LIST.get() as *mut *const msurface_t;
    (env.framedata_mark)();
    // This is a double loop because non-visible surface skipping has to be fast, and even if this is not the world model
    // (and hence no visibility checking) the input surface list and batch buffer are different formats so some processing
    // is necessary. (Luckily models have few surfaces.)
    let mut rest = if count > 0 { core::slice::from_raw_parts(list, count as usize) } else { &[] };
    while !rest.is_empty() {
        let (part, after) = rest.split_at(rest.len().min(BATCH));
        rest = after;
        let mut n = 0;
        if ent == *env.worldentity {
            let visible = *env.surfacevisible;
            for &i in part {
                // no branch, as visible surfaces and others alternate a lot; there is room for one more than are visible
                *batch.add(n) = surfaces.wrapping_offset(i as isize);
                n += (*visible.offset(i as isize) != 0) as usize;
            }
        } else {
            for &i in part {
                *batch.add(n) = surfaces.wrapping_offset(i as isize);
                n += 1;
            }
        }
        let mut k = 0;
        while k < n {
            // gather surfaces into a batch range
            let start = k;
            let texture = (**batch.add(start)).texture;
            let current = (env.currenttexture)(texture);
            (*rsurface).s.texture = current;
            while k < n && (**batch.add(k)).texture == texture {
                k += 1;
                if k + AHEAD < n {
                    prefetch(*batch.add(k + AHEAD));
                }
            }
            // now figure out what to do with this particular range of surfaces
            // VorteX: added MATERIALFLAG_NORTLIGHT
            let flags = (*current).currentmaterialflags;
            if flags & (mf::WALL | mf::NORTLIGHT) != mf::WALL || (*env.renderingwater && flags & WATERPLANE != 0) {
                continue;
            }
            if flags & mf::DEPTHSORTED != 0 {
                for j in start..k {
                    let surface = &**batch.add(j);
                    let center = sort_center(env, &*ent, surface);
                    let category = if (*(*rsurface).entity).flags & render::WORLDOBJECT != 0 {
                        sort::SKY
                    } else if flags & mf::NODEPTHTEST != 0 {
                        sort::HUD
                    } else {
                        (*current).transparentsort as u32
                    };
                    (env.addtransparent)(category, center.as_ptr(), ent, (surface as *const msurface_t).offset_from((*rsurface).s.modelsurfaces) as c_int);
                }
            } else if !*env.usingdeferredprepass {
                (env.renderlighting)((k - start) as c_int, batch.add(start));
            }
        }
    }
    (env.framedata_return)();
}

/// `R_Mod_DrawAddWaterPlanes`: tells the renderer about all surfaces that need water planes.
///
/// # Safety
/// `env` as the engine sets it up.
#[no_mangle]
pub unsafe extern "C" fn xrs_surf_addwaterplanes(env: *const Env, ent: *const entity_render_t) {
    let env = &*env;
    let model = (*ent).model;
    if model.is_null() {
        return;
    }
    (env.activate)(ent, true, false, false);
    let world = ent == *env.worldentity as *const _;
    let number = if !world && (*ent).entitynumber >= MAX_EDICTS { (*ent).entitynumber } else { 0 };
    let visible = *env.surfacevisible;
    for i in (*model).submodelsurfaces_start as isize..(*model).submodelsurfaces_end as isize {
        if world && *visible.offset(i) == 0 {
            continue;
        }
        let surface = (*model).data_surfaces.offset(i);
        if (*(*surface).texture).basematerialflags & WATERPLANE != 0 {
            (env.addwaterplane)(surface, number);
        }
    }
    (*env.rsurface).entity = null_mut(); // used only by R_GetCurrentTexture and RSurf_ActiveModelEntity
}
