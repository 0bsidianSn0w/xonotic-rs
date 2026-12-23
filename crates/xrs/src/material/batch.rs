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

//! Drawing a list of surfaces: `R_QueueModelSurfaceList` splits it into batches that share a texture and lightmap, and
//! each batch is drawn, put into the transparent queue, or skipped.

use super::env::{bound, gl, material as mf, render, Env};
use super::setup::{self, Setup};
use super::shader::pass;
use super::{texture, water};
use crate::rsurf::state::{NEED_ALLOWMULTIDRAW, NEED_VERTEX};
use crate::sys::{msurface_t, rtexture_t};
use crate::v4::prefetch;
use core::ffi::{c_int, c_void};
use core::ptr::{addr_of, addr_of_mut, null_mut};
use core::slice::from_raw_parts;

type List<'a> = &'a [*const msurface_t];

/// what the surfaces are drawn for
#[derive(Clone, Copy)]
pub struct Mode {
    pub writedepth: bool,
    /// only depth
    pub depthonly: bool,
    /// the deferred renderer's normals
    pub prepass: bool,
    /// 2D
    pub ui: bool,
}

/// the current texture's `currentmaterialflags`
#[inline(always)]
unsafe fn materialflags(env: &Env) -> c_int {
    (*(*env.rsurface).s.texture).currentmaterialflags
}

/// `RSurf_SetupDepthAndCulling`
///
/// # Safety
/// `env` as the engine sets it up, with a current texture.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_depth_and_culling(env: *const Env, ui: bool) {
    let env = &*env;
    let rs = &(*env.rsurface).s;
    let t = &*rs.texture;
    let flags = t.currentmaterialflags;
    // submodels are biased to avoid z-fighting with world surfaces that they
    // may be exactly overlapping (avoids z-fighting artifacts on certain
    // doors and things in Quake maps)
    (env.depthrange)(0.0, if flags & mf::SHORTDEPTHRANGE != 0 { 0.0625 } else { 1.0 });
    (env.polygonoffset_set)(rs.basepolygonfactor + t.biaspolygonfactor, rs.basepolygonoffset + t.biaspolygonoffset);
    (env.depthtest)((!ui && flags & mf::NODEPTHTEST == 0) as c_int);
    (env.cullface)(if flags & mf::NOCULLFACE != 0 { gl::NONE } else { *env.cullface_back });
}

unsafe fn draw(env: &Env, setup: Setup, list: List) {
    setup::surface(env, setup, list.len() as c_int, list.as_ptr());
    (env.drawbatch)();
}

/// water, refraction, reflection and camera surfaces: a batch per water plane
unsafe fn draw_water(env: &Env, list: List, writedepth: bool) {
    let mut start = 0;
    while start < list.len() {
        let plane = water::find(env, list[start]);
        let mut end = start + 1;
        while plane >= 0 && end < list.len() && water::find(env, list[end]) == plane {
            end += 1;
        }
        // without a plane (e.g. it got backface culled and thus didn't get one) we can just ignore the surface
        if plane >= 0 {
            let batch = &list[start..end];
            let waterplane = addr_of!((*env.water).waterplanes[plane as usize]);
            let flags = materialflags(env);
            if flags & (mf::WATERSHADER | mf::REFRACTION | mf::CAMERA) != 0 {
                // render water or distortion background
                (env.depthmask)(1);
                draw(env, Setup { pass: pass::BACKGROUND, waterplane, ..Setup::BASE }, batch);
                // blend surface on top
                (env.depthmask)(0);
                draw(env, Setup::BASE, batch);
            } else {
                // render surface with reflection texture as input
                (env.depthmask)((writedepth && flags & mf::BLENDED == 0) as c_int);
                draw(env, Setup { waterplane, ..Setup::BASE }, batch);
            }
        }
        start = end;
    }
}

/// `R_DrawModelTextureSurfaceList`
unsafe fn draw_list(env: &Env, list: List, mode: Mode) {
    xrs_material_depth_and_culling(env, mode.ui);
    if *env.r_showsurfaces != 0 && *env.showdebug {
        (env.drawshowsurfaces)(list.len() as c_int, list.as_ptr(), mode.writedepth);
        return;
    }
    let flags = materialflags(env);
    if water::is_water(flags) && (*env.water).renderingscene {
        return;
    }
    if mode.prepass {
        // render screenspace normalmap to texture
        (env.depthmask)(1);
        draw(env, Setup { pass: pass::DEFERREDGEOMETRY, ..Setup::BASE }, list);
    } else if water::is_water(flags) {
        draw_water(env, list, mode.writedepth);
    } else {
        (env.depthmask)((mode.writedepth && flags & mf::BLENDED == 0) as c_int);
        draw(env, Setup { notrippy: flags & mf::SKY != 0 || mode.ui, ui: mode.ui, ..Setup::BASE }, list);
    }
}

/// `R_DrawModelTextureSurfaceList`, for the transparent queue and custom surfaces
///
/// # Safety
/// `env` as the engine sets it up, with a current texture; `list` has `count` surfaces of the active model, with it.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_draw_list(env: *const Env, count: c_int, list: *const *const msurface_t, writedepth: bool, prepass: bool, ui: bool) {
    if count > 0 {
        draw_list(&*env, from_raw_parts(list, count as usize), Mode { writedepth, depthonly: false, prepass, ui });
    }
}

/// `R_ProcessTransparentTextureSurfaceList`: transparent surfaces get pushed off into the transparent queue
unsafe fn queue_transparent(env: &Env, list: List) {
    const SKY: c_int = 0;
    const HUD: c_int = 2;
    let rs = &*env.rsurface;
    let (ent, t) = (&*rs.entity, &*rs.s.texture);
    let category = if ent.flags & render::WORLDOBJECT != 0 {
        SKY
    } else if t.currentmaterialflags & mf::NODEPTHTEST != 0 {
        HUD
    } else {
        *(addr_of!(t.transparentsort) as *const c_int)
    };
    let nearest = *env.r_transparent_sortsurfacesbynearest != 0;
    let offset = (ent.transparent_offset != 0.0).then(|| (*env.view_forward).map(|f| f * ent.transparent_offset));
    for &surface in list {
        let (mins, maxs) = (&(*surface).mins, &(*surface).maxs);
        let center = if nearest {
            [0, 1, 2].map(|i| bound(mins[i], rs.s.localvieworigin[i], maxs[i]))
        } else {
            [0, 1, 2].map(|i| (mins[i] + maxs[i]) * 0.5)
        };
        let mut center = rs.s.matrix.transform(&center);
        if let Some(offset) = offset {
            center = [0, 1, 2].map(|i| center[i] + offset[i]);
        }
        (env.addtransparent)(category, center.as_ptr(), surface.offset_from(rs.s.modelsurfaces) as c_int);
    }
}

/// `R_DrawTextureSurfaceList_DepthOnly`
unsafe fn draw_depth(env: &Env, list: List) {
    let flags = materialflags(env);
    if flags & (mf::NODEPTHTEST | mf::BLENDED | mf::ALPHATEST) != 0 {
        return;
    }
    if (*env.water).renderingscene && flags & (mf::WATERSHADER | mf::REFLECTION) != 0 {
        return;
    }
    xrs_material_depth_and_culling(env, false);
    let s = addr_of_mut!((*env.rsurface).s);
    (env.prepare)(s, env.rsurf_env, NEED_VERTEX | NEED_ALLOWMULTIDRAW, list.len() as c_int, list.as_ptr());
    let vertex3f = (*s).batch.vertex3f;
    (env.prepare_vertex3f)((*s).batchnumvertices, vertex3f.data, vertex3f.buffer, vertex3f.offset);
    (env.setupdepth)(false, false, !(*s).batchskeletaltransform3x4.is_null());
    (env.drawbatch)();
}

/// `R_ProcessModelTextureSurfaceList`: what to do with a batch
unsafe fn process(env: &Env, list: List, mode: Mode) {
    let flags = materialflags(env);
    let showsurfaces = *env.r_showsurfaces;
    if mode.ui {
        draw_list(env, list, mode);
    } else if mode.depthonly {
        draw_depth(env, list);
    } else if mode.prepass {
        if flags & mf::WALL == 0 {
        } else if flags & mf::DEPTHSORTED != 0 {
            queue_transparent(env, list);
        } else {
            draw_list(env, list, mode);
        }
    } else if flags & mf::SKY != 0 && (showsurfaces == 0 || showsurfaces == 3) {
        (env.drawsky)(list.len() as c_int, list.as_ptr());
    } else if flags & mf::WALL == 0 {
    } else if flags & mf::DEPTHSORTED != 0 || showsurfaces == 3 && flags & mf::ALPHATEST != 0 {
        // in the deferred case, transparent surfaces were queued during prepass
        if !*env.usingdeferredprepass {
            queue_transparent(env, list);
        }
    } else {
        // the alphatest check is to make sure we write depth for anything we skipped on the depth-only pass earlier
        draw_list(env, list, Mode { writedepth: mode.writedepth || flags & mf::ALPHATEST != 0, ..mode });
    }
}

/// `R_QueueModelSurfaceList`: breaks the surface list down into batches by texture and lightmap.
///
/// # Safety
/// `env` as the engine sets it up, with an active entity; `list` has `count` surfaces of its model.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_queue(
    env: *const Env, count: c_int, list: *const *const msurface_t, flagsmask: c_int, writedepth: bool, depthonly: bool, prepass: bool, ui: bool,
) {
    let env = &*env;
    let mode = Mode { writedepth, depthonly, prepass, ui };
    (env.framedata_mark)();
    let mut rest: List = if count > 0 { from_raw_parts(list, count as usize) } else { &[] };
    while let [first, ..] = *rest {
        // this is the base texture pointer, rsurface.texture is the
        // current frame/skin the texture is directing us to use (for example
        // if a model has 2 skins and it is on skin 1, then skin 0 tells us to
        // use skin 1 instead)
        let base = (*first).texture;
        let s = addr_of_mut!((*env.rsurface).s);
        (*s).texture = texture::current(env, base);
        let flags = materialflags(env);
        // if this texture is not the kind we want, skip ahead to the next one
        let wanted = flags & flagsmask != 0 && flags & mf::NODRAW == 0;
        let mut lightmap: *mut rtexture_t = null_mut();
        let bylightmap = wanted && !depthonly && !prepass;
        if wanted {
            let mut deluxemap = null_mut();
            if bylightmap {
                lightmap = (*first).lightmaptexture;
                deluxemap = (*first).deluxemaptexture;
            }
            (*s).lightmaptexture = lightmap as *mut c_void;
            (*s).deluxemaptexture = deluxemap as *mut c_void;
            (*s).uselightmaptexture = !lightmap.is_null();
        }
        // scan ahead until we find a different texture or lightmap state
        let mut n = 1;
        while n < rest.len() {
            // the surfaces of a list are all over the memory; preparing the batch reads the same cache lines
            if let Some(&ahead) = rest.get(n + 6) {
                prefetch(ahead);
            }
            let surface = &*rest[n];
            if surface.texture != base || bylightmap && surface.lightmaptexture != lightmap {
                break;
            }
            n += 1;
        }
        let (batch, others) = rest.split_at(n);
        if wanted {
            process(env, batch, mode);
        }
        rest = others;
    }
    (env.framedata_return)();
}
