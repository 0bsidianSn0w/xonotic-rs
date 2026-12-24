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

//! The submodels of a map: the world and its doors, lifts and so on. For each, which part of the trees, faces and
//! brushes is its own, how large it is, and which faces have to be lit again when a light flickers.

use super::hull::xrs_q1bsp_pointsupercontents;
use super::q1::check_clipnodes;
use super::tree::{check_nodes, set_parents};
use super::{long_at, records};
use crate::q3load::lump::*;
use crate::sys::{mmodel_s, mnode_s, model_brush_lightstyleinfo_s, model_t, msurface_s};
use core::ffi::c_int;

const SUPERCONTENTS_SOLID: c_int = 1;
const MATERIALFLAG_SKY: c_int = 0x80;
const CONTENTS_EMPTY: c_int = -1;
/// the hulls of Quake and Half-Life in the file
const FILE_HULLS: usize = 4;

/// Mod_BSP_LoadSubmodels; Quake 2 (`q2`) has one hull and no number of leafs
///
/// # Safety
/// `loader` valid, for the lump.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_submodels(loader: *const Loader, q2: bool) {
    (*loader).run(|l| {
        let funnysize = c"Mod_BSP_LoadSubmodels: funny lump size in %s";
        if q2 {
            load(l, records::<48>(l, funnysize)?, 1)
        } else {
            load(l, records::<64>(l, funnysize)?, FILE_HULLS)
        }
    })
}

unsafe fn load<const N: usize>(l: &Loader, records: &[[u8; N]], hulls: usize) -> Result {
    let submodels = l.alloc::<mmodel_s>(records.len());
    (*l.model).brushq1.submodels = submodels;
    (*l.model).brush.numsubmodels = records.len() as c_int;
    for (out, r) in slice_mut(submodels, records.len() as c_int).iter_mut().zip(records) {
        // spread out the bounds by a pixel
        out.mins = [0, 4, 8].map(|i| float(r, i) - 1.0);
        out.maxs = [12, 16, 20].map(|i| float(r, i) + 1.0);
        out.origin = [24, 28, 32].map(|i| float(r, i));
        for (j, head) in out.headnode[..hulls].iter_mut().enumerate() {
            *head = long_at(r, 36 + j * 4);
        }
        if hulls == FILE_HULLS {
            out.visleafs = long_at(r, 52);
        }
        out.firstface = long_at(r, N - 8);
        out.numfaces = long_at(r, N - 4);
    }
    Ok(())
}

/// xrs_bspstyles_t of model_brush.c: where the next submodel stores the faces of its light styles
#[repr(C)]
pub struct Cursor {
    pub styles: *mut model_brush_lightstyleinfo_s,
    pub surfaces: *mut c_int,
}

/// the faces of a submodel that are in the map
unsafe fn surfaces_of<'a>(model: *const model_t, first: c_int, count: c_int) -> &'a mut [msurface_s] {
    if count <= 0 { &mut [] } else { slice_mut((*model).data_surfaces.add(first as usize), count) }
}

/// Checks the submodels, and allocates memory for the lists of all of them, which are in `cursor` then. (The first of
/// it is Mod_MakeSortedSurfaces's.)
///
/// The C has no checks here, so all errors are new: root nodes and faces that don't exist, and trees that aren't. The
/// clipping hulls of a submodel that start at a node that doesn't exist are empty: maps can be compiled without them,
/// and then all of them start at the missing node 0.
///
/// # Safety
/// `loader` valid, the whole map is loaded; `cursor` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_preparesubmodels(loader: *const Loader, q2: bool, cursor: *mut Cursor) {
    (*loader).run(|l| {
        let model = l.model;
        let brush = &raw const (*model).brush;
        let submodels = slice_mut((*model).brushq1.submodels, (*brush).numsubmodels);
        let (num_nodes, num_leafs, num_surfaces) = ((*brush).num_nodes, (*brush).num_leafs, (*model).num_surfaces);
        let num_clipnodes = (*model).brushq1.numclipnodes;
        let mut total = 0usize;
        for sub in submodels.iter_mut() {
            let head = sub.headnode[0];
            // only Quake 2 has submodels that are just a leaf (in base3.bsp)
            if head >= num_nodes || (head < 0 && !(q2 && -1 - head < num_leafs)) {
                return number_error(c"Mod_BSP_LoadSubmodels: invalid head node %i (map has %i nodes, %i leafs)", [head, num_nodes, num_leafs]);
            }
            if !q2 {
                for head in &mut sub.headnode[1..FILE_HULLS] {
                    if *head >= num_clipnodes {
                        *head = CONTENTS_EMPTY;
                    }
                }
            }
            if sub.firstface.checked_add(sub.numfaces).is_none() || (sub.numfaces > 0 && !in_range(sub.firstface, sub.numfaces, num_surfaces)) {
                return number_error(c"Mod_BSP_LoadSubmodels: invalid face range %i : %i (map has %i faces)", [sub.firstface, sub.numfaces, num_surfaces]);
            }
            for surface in surfaces_of(model, sub.firstface, sub.numfaces) {
                total += (*surface.lightmapinfo).styles.iter().filter(|&&s| s != 255).count();
            }
        }
        if total > c_int::MAX as usize / 8 {
            return map_error(c"Mod_BSP_LoadSubmodels: too many faces in the submodels of %s");
        }
        check_nodes(l, submodels.iter().filter_map(|sub| usize::try_from(sub.headnode[0]).ok()))?;
        if !q2 {
            check_clipnodes(l, submodels.iter().flat_map(|sub| &sub.headnode[1..FILE_HULLS]).filter_map(|&head| usize::try_from(head).ok()))?;
        }
        let lists = l.alloc::<c_int>(num_surfaces as usize + total);
        (*model).modelsurfaces_sorted = lists;
        *cursor = Cursor { styles: l.alloc(submodels.len() * 255), surfaces: lists.wrapping_add(num_surfaces as usize) };
        Ok(())
    })
}

/// Sets up submodel `i` in `model`, which is a copy of the whole map: its roots, faces, brushes (Quake 2) and size.
///
/// # Safety
/// `loader` valid, xrs_bsp_preparesubmodels was called; `model` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_submodel(loader: *const Loader, model: *mut model_t, i: c_int, q2: bool) {
    (*loader).run(|l| {
        let (brush, q1) = (&raw const (*model).brush, &raw mut (*model).brushq1);
        let sub = &*(*q1).submodels.add(i as usize);
        let head = sub.headnode[0];
        let hulls = &mut (*q1).hulls;
        hulls[0].firstclipnode = head;
        if !q2 {
            for (hull, &head) in hulls.iter_mut().zip(&sub.headnode).skip(1) {
                hull.firstclipnode = head;
                hull.lastclipnode = (*q1).numclipnodes - 1;
            }
        }
        (*model).submodelsurfaces_start = sub.firstface;
        (*model).submodelsurfaces_end = sub.firstface + sub.numfaces;

        if q2 {
            let root = if head >= 0 { (*brush).data_nodes.add(head as usize) } else { (*brush).data_leafs.add((-1 - head) as usize) as *mut mnode_s };
            // the brushes are those between the first and last in the leafs
            let (mut first, mut last) = ((*brush).num_brushes, 0);
            set_parents(l, root, |leaf| {
                for &b in slice(leaf.firstleafbrush, leaf.numleafbrushes) {
                    first = first.min(b);
                    last = last.max(b);
                }
            })?;
            // (a map without any brushes has 1 here in the C)
            ((*model).firstmodelbrush, (*model).nummodelbrushes) = if first <= last && (*brush).num_brushes > 0 { (first, last + 1 - first) } else { (0, 0) };
        } else {
            // xrs_q1bsp_nodes has done this for the world
            if i != 0 || head != 0 {
                set_parents(l, (*brush).data_nodes.add(head as usize), |_| ())?;
            }
            no_shadow_skies(model, sub);
        }

        ((*model).normalmins, (*model).normalmaxs) = (sub.mins, sub.maxs);
        rotated_bounds(model);
        Ok(())
    })
}

/// The bounds of a model that turns, from its own: a cylinder and a sphere around the origin
pub(super) unsafe fn rotated_bounds(model: *mut model_t) {
    let (mins, maxs) = ((*model).normalmins, (*model).normalmaxs);
    // the furthest corner from the origin; fabs and max are of doubles in the C
    let corner: [f32; 3] = core::array::from_fn(|i| {
        let (a, b) = (mins[i].abs(), maxs[i].abs());
        if a > b { a } else { b }
    });
    let yaw = corner[0] * corner[0] + corner[1] * corner[1];
    let radius = (yaw + corner[2] * corner[2]) as f64;
    let (yaw, radius) = ((yaw as f64).sqrt() as f32, radius.sqrt() as f32);
    (*model).yawmins = [-yaw, -yaw, mins[2]];
    (*model).yawmaxs = [yaw, yaw, maxs[2]];
    (*model).rotatedmins = [-radius; 3];
    (*model).rotatedmaxs = [radius; 3];
    (*model).radius = radius;
    (*model).radius2 = radius * radius;
}

/// Mod_Q1BSP_AssignNoShadowSkySurfaces: sky faces with something else than a solid behind them (sky contents, in the
/// logo at the start of e1m5) get a texture that casts no shadow.
unsafe fn no_shadow_skies(model: *mut model_t, sub: &mmodel_s) {
    for surface in surfaces_of(model, sub.firstface, sub.numfaces) {
        // (there is no texture if another submodel has the same face)
        let Some(texture) = surface.texture.as_ref() else { continue };
        if texture.basematerialflags & MATERIALFLAG_SKY == 0 || surface.num_vertices == 0 {
            continue;
        }
        let normal = &*((*model).surfmesh.data_normal3f.add(3 * surface.num_firstvertex as usize) as *const [f32; 3]);
        let behind = core::array::from_fn(|i| 0.5 * surface.mins[i] + 0.5 * surface.maxs[i] + -0.25 * normal[i]);
        if xrs_q1bsp_pointsupercontents(model, &behind) & SUPERCONTENTS_SOLID == 0 {
            surface.texture = texture.skynoshadowtexture;
        }
    }
}

/// Lists the faces of the submodel in `model` by light style, so that those of a flickering light are found quickly.
/// Returns false if the submodel has no faces.
///
/// # Safety
/// `model` was set up by xrs_bsp_submodel, `cursor` is the one of the map; each submodel is done once.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_lightstyles(model: *mut model_t, cursor: *mut Cursor) -> bool {
    let (start, end) = ((*model).submodelsurfaces_start, (*model).submodelsurfaces_end);
    if start >= end {
        return false;
    }
    let surfaces = surfaces_of(model, start, end - start);
    let mut counts = [0usize; 256];
    for surface in &*surfaces {
        for s in (*surface.lightmapinfo).styles {
            counts[s as usize] += 1;
        }
    }
    let infos = (*cursor).styles;
    let mut number = 0;
    let mut numbers = [0usize; 256];
    // (255 is no style)
    for (k, &count) in counts[..255].iter().enumerate().filter(|(_, &count)| count > 0) {
        *infos.add(number) = model_brush_lightstyleinfo_s { style: k as c_int, value: 0, numsurfaces: 0, surfacelist: (*cursor).surfaces };
        (*cursor).surfaces = (*cursor).surfaces.add(count);
        numbers[k] = number;
        number += 1;
    }
    for (i, surface) in surfaces.iter().enumerate() {
        for s in (*surface.lightmapinfo).styles.into_iter().filter(|&s| s != 255) {
            let info = &mut *infos.add(numbers[s as usize]);
            *info.surfacelist.add(info.numsurfaces as usize) = start + i as c_int;
            info.numsurfaces += 1;
        }
    }
    (*model).brushq1.num_lightstyles = number as c_int;
    (*model).brushq1.data_lightstyleinfo = infos;
    (*cursor).styles = infos.add(number);
    true
}
