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

//! `R_DrawModelSurfaces`: which surfaces of a model to draw, before they are sorted into batches.

use super::env::{count, int, stat, Env};
use crate::material::env::material as mf;
use crate::material::surfaces::{xrs_material_dirty_lightmaps, xrs_material_sorted_positions, xrs_material_surfaces, xrs_material_visible_surfaces};
use crate::sys::{entity_render_t, model_t, msurface_t};
use core::cell::UnsafeCell;
use core::ffi::{c_int, c_void};
use core::ptr::{null, null_mut};

/// A bit per surface of the world, only used within one call. The renderer has one thread.
struct Bits(UnsafeCell<Vec<u64>>);
unsafe impl Sync for Bits {}
static BITS: Bits = Bits(UnsafeCell::new(Vec::new()));

/// `R_MakeSortedSurfacePositions`: the inverse of modelsurfaces_sorted, if the surfaces of the world model are only
/// sorted among themselves
unsafe fn make_positions(env: &Env, model: &mut model_t) {
    let (start, n) = (model.submodelsurfaces_start, model.submodelsurfaces_end - model.submodelsurfaces_start);
    model.modelsurfaces_sortedpos_checked = true;
    if n <= 0 || model.modelsurfaces_sorted.is_null() {
        return;
    }
    let pos = (env.modelalloc)(model, n as usize * size_of::<c_int>()) as *mut c_int;
    if xrs_material_sorted_positions(model.modelsurfaces_sorted.offset(start as isize), start, n, pos) {
        model.modelsurfaces_sortedpos = pos;
    } else {
        (env.free)(pos as *mut c_void);
    }
}

/// `R_VisibleSurfacesSorted`: the surfaces of the world the view sees, in the order of modelsurfaces_sorted
unsafe fn visible_world(env: &Env, model: &model_t, list: *mut *const msurface_t) -> c_int {
    let (start, n) = (model.submodelsurfaces_start as isize, model.submodelsurfaces_end - model.submodelsurfaces_start);
    let bits = &mut *BITS.0.get();
    let words = (n as usize).div_ceil(64);
    if bits.len() < words {
        bits.resize(words, 0);
    }
    let visible = (*env.viewcache).world_surfacevisible.offset(start);
    xrs_material_visible_surfaces(model.data_surfaces, visible, model.modelsurfaces_sorted.offset(start), model.modelsurfaces_sortedpos, n, bits.as_mut_ptr(), list)
}

/// Rebuilds the lightmaps whose light changed (Quake 1 maps)
unsafe fn update_lightmaps(env: &Env, ent: *const entity_render_t, model: &model_t, list: &[*const msurface_t]) {
    let update = model.brushq1.lightmapupdateflags;
    xrs_material_dirty_lightmaps(model.brushq1.data_lightstyleinfo, model.brushq1.num_lightstyles, env.lightstylevalue, update.cast());
    let build = |surface: *const msurface_t| (env.buildlightmap)(ent, surface as *mut msurface_t, int(env.r_q1bsp_lightmap_updates_combine));
    if int(env.r_q1bsp_lightmap_updates_hidden_surfaces) != 0 {
        // Uploading textures less often (about 10 times a second for animated lightstyles) by including the surfaces
        // that are not visible, those of the submodels of the world too.
        for i in 0..model.num_surfaces.max(0) as usize {
            if *update.add(i) != 0 {
                build(model.data_surfaces.add(i));
            }
        }
    } else {
        for &surface in list {
            if *update.offset(surface.offset_from(model.data_surfaces)) != 0 {
                build(surface);
            }
        }
    }
}

/// `R_DrawModelSurfaces`
///
/// # Safety
/// `env` as the engine sets it up, `ent` valid.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_frame_modelsurfaces(env: *const Env, ent: *mut entity_render_t, skysurfaces: bool, writedepth: bool, depthonly: bool, debug: bool, prepass: bool, ui: bool) {
    let env = &*env;
    let model = (*ent).model;
    if model.is_null() {
        return;
    }
    if *env.maxsurfacelist < (*model).num_surfaces {
        *env.maxsurfacelist = (*model).num_surfaces;
        if !(*env.surfacelist).is_null() {
            (env.free)(*env.surfacelist as *mut c_void);
        }
        *env.surfacelist = (env.alloc)((*model).num_surfaces as usize * size_of::<*const msurface_t>()) as *mut *const msurface_t;
    }

    let showsurfaces = int(env.r_showsurfaces);
    if showsurfaces != 0 && showsurfaces != 3 {
        (env.activate)(ent, false, false, false);
    } else if prepass {
        (env.activate)(ent, true, true, true);
    } else if depthonly {
        (env.activate)(ent, (*model).wantnormals, (*model).wanttangents, false);
    } else {
        (env.activate)(ent, true, true, false);
    }

    let rsurface = (*env.material).rsurface;
    if debug {
        (env.drawdebugmodel)();
        (*rsurface).entity = null_mut();
        return;
    }
    let (start, end) = ((*model).submodelsurfaces_start, (*model).submodelsurfaces_end);
    if start >= end {
        return;
    }
    (*rsurface).s.lightmaptexture = null_mut();
    (*rsurface).s.deluxemaptexture = null_mut();
    (*rsurface).s.uselightmaptexture = false;
    (*rsurface).s.texture = null_mut();
    (*rsurface).s.rtlight = null();

    let isworld = ent == *(*env.material).worldentity;
    if isworld && !(*model).modelsurfaces_sortedpos_checked {
        make_positions(env, &mut *model);
    }
    let model = &*model;
    let list = *env.surfacelist;
    let n = if isworld {
        if !model.modelsurfaces_sortedpos.is_null() {
            visible_world(env, model, list)
        } else {
            xrs_material_surfaces(model.data_surfaces, model.modelsurfaces_sorted, (*env.viewcache).world_surfacevisible, start, end, list)
        }
    } else {
        // the surfaces of the user interface keep their order
        xrs_material_surfaces(model.data_surfaces, if ui { null() } else { model.modelsurfaces_sorted }, null(), start, end, list)
    };
    if isworld && n == 0 {
        (*rsurface).entity = null_mut();
        return;
    }

    let q1 = &model.brushq1;
    if !q1.lightmapupdateflags.is_null() && !skysurfaces && !depthonly && !prepass && q1.num_lightstyles != 0 && *env.lightmapintensity > 0.0 && int(env.r_q1bsp_lightmap_updates_enabled) != 0 {
        update_lightmaps(env, ent, model, core::slice::from_raw_parts(list, n as usize));
    }

    (env.queuesurfaces)(ent, n, list, if skysurfaces { mf::SKY } else { mf::WALL }, writedepth, depthonly, prepass, ui);

    if int(env.r_speeds) != 0 && !skysurfaces && !depthonly {
        count(env, stat::ENTITIES_SURFACES, n);
        // read again: drawing may have needed a longer list
        for &surface in core::slice::from_raw_parts(*env.surfacelist, n as usize) {
            count(env, stat::ENTITIES_TRIANGLES, (*surface).num_triangles);
        }
    }
    (*rsurface).entity = null_mut();
}
