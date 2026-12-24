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

//! `R_View_WorldVisibility`: which leafs and surfaces of the world a view can see.

use super::cull::{Planes, NEARCLIP};
use super::env::{bit, stat, Env};
use crate::sys::{mleaf_t, model_t};
use crate::v4::c_int as float_to_int;
use crate::vis;
use core::ffi::{c_int, c_void};
use core::mem::MaybeUninit;

extern "C" {
    /// Mem_Alloc(pool, size) of the engine (zeroed)
    fn xrs_mem_alloc(pool: *mut c_void, size: usize) -> *mut c_void;
}

/// the most leafs that wait to be visited
const LEAFSTACK: usize = 8192;

/// marks a leaf and its surfaces as visible
#[inline(always)]
unsafe fn mark(leaf: &mleaf_t, index: usize, leafvisible: *mut u8, surfacevisible: *mut u8) {
    *leafvisible.add(index) = 1;
    for i in 0..leaf.numleafsurfaces.max(0) as usize {
        *surfacevisible.offset(*leaf.firstleafsurface.add(i) as isize) = 1;
    }
}

/// Every leaf on screen, if its cluster is `wanted`. Returns how many. Similar to quake's RecursiveWorldNode, but
/// without cache misses.
#[inline(always)]
unsafe fn all_leafs(env: &Env, model: &model_t, wanted: impl Fn(c_int) -> bool) -> c_int {
    let frustum = Planes::new(env.frustum, *env.numfrustumplanes, NEARCLIP, *env.r_trippy != 0);
    let (leafvisible, surfacevisible) = (*env.leafvisible, *env.surfacevisible);
    let mut count = 0;
    for j in 0..model.brush.num_leafs.max(0) as usize {
        let leaf = &*model.brush.data_leafs.add(j);
        if wanted(leaf.clusterindex) && !frustum.cull(&leaf.mins, &leaf.maxs) {
            count += 1;
            mark(leaf, j, leafvisible, surfacevisible);
        }
    }
    count
}

/// The leafs of the clusters in the PVS that are on screen.
unsafe fn pvs_leafs(env: &Env, model: *mut model_t) {
    let num_leafs = (*model).brush.num_leafs.max(0) as usize;
    if (*model).brush.data_leafclusters.is_null() {
        let clusters = xrs_mem_alloc((*model).mempool as *mut c_void, num_leafs * 4) as *mut c_int;
        for j in 0..num_leafs {
            *clusters.add(j) = (*(*model).brush.data_leafs.add(j)).clusterindex;
        }
        (*model).brush.data_leafclusters = clusters;
    }
    if !(*model).brush.clusterleafs_checked {
        vis::xrs_vis_make_cluster_leafs(model);
    }
    let count = vis::xrs_vis_pvs_leafs(model, env.frustum, *env.numfrustumplanes, *env.r_trippy, *env.pvsbits, *env.leafvisible, *env.surfacevisible);
    env.count(stat::WORLD_LEAFS, count);
}

/// Follows portals leading outward from the leaf of the viewer, does not venture offscreen or into leafs that are not
/// visible. Faster than Quake's RecursiveWorldNode and vastly better in unvised maps, often culls some surfaces that
/// pvs alone would miss (such as a room in pvs that is hidden behind a wall, but the passage leading to the room is
/// off-screen).
unsafe fn portal_flow(env: &Env, model: &model_t, viewleaf: *mut mleaf_t) {
    let frustum = Planes::new(env.frustum, *env.numfrustumplanes, NEARCLIP, *env.r_trippy != 0);
    let (leafvisible, surfacevisible, pvs) = (*env.leafvisible, *env.surfacevisible, *env.pvsbits);
    let leafs = model.brush.data_leafs;
    // the nearclip plane can easily end up culling portals in certain perfectly-aligned views, causing view blackouts
    let cullbias = *env.r_nearclip * 2.0;
    let (mut numleafs, mut numportals) = (0, 0);
    let mut stack: MaybeUninit<[*mut mleaf_t; LEAFSTACK]> = MaybeUninit::uninit();
    let stack = stack.as_mut_ptr() as *mut *mut mleaf_t;
    *stack = viewleaf;
    let mut top = 1;
    while top > 0 {
        top -= 1;
        let leaf = &**stack.add(top);
        let index = (leaf as *const mleaf_t).offset_from(leafs) as usize;
        if *leafvisible.add(index) != 0 || leaf.clusterindex < 0 {
            continue;
        }
        numleafs += 1;
        mark(leaf, index, leafvisible, surfacevisible);
        // follow portals into other leafs that have not been visited yet, are visible in the pvs, and whose portal is
        // on the screen
        let mut portal = leaf.portals;
        while !portal.is_null() {
            let p = &mut *portal;
            portal = p.next;
            numportals += 1;
            if *leafvisible.add((p.past as *const mleaf_t).offset_from(leafs) as usize) != 0 || !bit(pvs, (*p.past).clusterindex) {
                continue;
            }
            let mins = p.mins.map(|m| m - cullbias);
            let maxs = p.maxs.map(|m| m + cullbias);
            if frustum.cull(&mins, &maxs) {
                continue;
            }
            if *env.r_vis_trace != 0 {
                let now = *env.realtime;
                if p.tracetime != now && cansee(env, float_to_int(*env.r_vis_trace_samples_value), &mins, &maxs) {
                    p.tracetime = now;
                }
                if now - p.tracetime > *env.r_vis_trace_delay as f64 {
                    continue;
                }
            }
            if top >= LEAFSTACK {
                break;
            }
            *stack.add(top) = p.past;
            top += 1;
        }
    }
    env.count(stat::WORLD_LEAFS, numleafs);
    env.count(stat::WORLD_PORTALS, numportals);
}

/// whether a few random lines from the viewer reach the box
unsafe fn cansee(env: &Env, samples: c_int, mins: &[f32; 3], maxs: &[f32; 3]) -> bool {
    let (jitter, enlarge, expand, pad) = (*env.r_vis_trace_eyejitter, *env.r_vis_trace_enlarge, *env.r_vis_trace_expand, *env.r_vis_trace_pad);
    (env.canseebox)(samples, jitter, enlarge, expand, pad, env.view_origin as *const f32, mins.as_ptr(), maxs.as_ptr())
}

/// `R_View_WorldVisibility_CullSurfaces`: takes the marks off the surfaces that are off screen, or with
/// r_vis_trace_surfaces hidden.
unsafe fn cull_surfaces(env: &Env, model: *mut model_t) {
    if *env.r_trippy != 0 || *env.r_usesurfaceculling < 1 {
        return;
    }
    let visible = *env.surfacevisible;
    vis::xrs_vis_cull_surfaces(model, env.frustum, *env.numfrustumplanes, 0, visible);
    if *env.r_vis_trace_surfaces == 0 {
        return;
    }
    let m = &*model;
    for i in m.submodelsurfaces_start as isize..m.submodelsurfaces_end as isize {
        if *visible.offset(i) != 0 {
            let surface = &*m.data_surfaces.offset(i);
            if !cansee(env, *env.r_vis_trace_samples, &surface.mins, &surface.maxs) {
                *visible.offset(i) = 0;
            }
        }
    }
}

/// `R_View_WorldVisibility`
///
/// # Safety
/// `env` as the engine sets it up, with arrays for the leafs and surfaces of the world.
#[no_mangle]
pub unsafe extern "C" fn xrs_surf_worldvisibility(env: *const Env, forcenovis: bool) {
    let env = &*env;
    let model = *env.worldmodel;
    if model.is_null() || *env.r_lockvisibility != 0 {
        return;
    }
    let brush = &(*model).brush;

    // clear the visible surface and leaf flags arrays
    core::ptr::write_bytes(*env.surfacevisible, 0, (*model).num_surfaces.max(0) as usize);
    let lockpvs = *env.r_lockpvs != 0;
    if !lockpvs {
        core::ptr::write_bytes(*env.leafvisible, 0, brush.num_leafs.max(0) as usize);
    }
    *env.novis = false;

    if *env.usecustompvs {
        // simply cull each marked leaf to the frustum (view pyramid)
        let pvs = *env.pvsbits;
        let count = all_leafs(env, &*model, |cluster| bit(pvs, cluster));
        env.count(stat::WORLD_LEAFS, count);
    } else {
        let origin = env.view_origin as *const f32;
        // if possible find the leaf the view origin is in
        let viewleaf = brush.PointInLeaf.map_or(core::ptr::null_mut(), |f| f(model, origin));
        // if possible fetch the visible cluster bits
        if let (false, Some(fatpvs)) = (lockpvs, brush.FatPVS) {
            fatpvs(model, origin, 2.0, env.pvsbits, *env.mempool, false);
        }
        let portalculling = *env.r_useportalculling;
        if viewleaf.is_null() || (*viewleaf).clusterindex < 0 || forcenovis || *env.usevieworiginculling == 0 {
            // floating around in the void (no pvs data available, and no portals available): use all on-screen leafs
            *env.novis = true;
            let count = all_leafs(env, &*model, |cluster| cluster >= 0);
            env.count(stat::WORLD_LEAFS, count);
        } else if brush.data_portals.is_null() || portalculling < 1 || (portalculling < 2 && *env.r_novis == 0) {
            pvs_leafs(env, model);
        } else {
            portal_flow(env, &*model, viewleaf);
        }
    }
    cull_surfaces(env, model);
}
