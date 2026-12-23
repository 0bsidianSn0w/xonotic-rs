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

//! The submodels, and the BSP tree: which brushes and surfaces are in each leaf, the nodes, and what is visible.

use super::geometry::copy_indices;
use super::lump::*;
use crate::sys::{mleaf_s, mnode_s, q3dmodel_s};
use core::ffi::{c_int, CStr};
use core::ptr::null_mut;

/// Mod_Q3BSP_LoadModels
///
/// # Safety
/// `loader` and `lump` valid, xrs_q3load_header was called, the brushes and surfaces are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_models(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let records = l.records::<40>(&*lump, c"Mod_Q3BSP_LoadModels: funny lump size in %s")?;
        let q3 = &raw mut (*l.model).brushq3;
        let count = records.len() as c_int;
        (*q3).data_models = l.alloc(records.len());
        (*q3).num_models = count;
        let (num_surfaces, num_brushes) = ((*l.model).num_surfaces, (*l.model).brush.num_brushes);
        for (out, r) in slice_mut((*q3).data_models, count).iter_mut().zip(records) {
            let model = q3dmodel_s {
                mins: [float(r, 0), float(r, 4), float(r, 8)],
                maxs: [float(r, 12), float(r, 16), float(r, 20)],
                firstface: int(r, 24),
                numfaces: int(r, 28),
                firstbrush: int(r, 32),
                numbrushes: int(r, 36),
            };
            let (n, c) = (model.firstface, model.numfaces);
            if !in_range(n, c, num_surfaces) {
                return number_error(c"Mod_Q3BSP_LoadModels: invalid face range %i : %i (%i faces)", [n, n.wrapping_add(c), num_surfaces]);
            }
            let (n, c) = (model.firstbrush, model.numbrushes);
            if !in_range(n, c, num_brushes) {
                return number_error(c"Mod_Q3BSP_LoadModels: invalid brush range %i : %i (%i brushes)", [n, n.wrapping_add(c), num_brushes]);
            }
            *out = model;
        }
        Ok(())
    })
}

/// A list of numbers below `limit`: stores it at `data` and `num`, or gives the `invalid` error.
unsafe fn index_list(l: &Loader, lump: &Lump, data: *mut *mut c_int, num: *mut c_int, limit: c_int, funnysize: &'static CStr, invalid: &'static CStr) -> Result {
    let records = l.records::<4>(lump, funnysize)?;
    let count = records.len() as c_int;
    *data = l.alloc(records.len());
    *num = count;
    let out = slice_mut(*data, count);
    if !copy_indices(records, out, limit) {
        let bad = out.iter().find(|&&n| n < 0 || n >= limit).copied().unwrap_or(0);
        return number_error(invalid, [bad, limit]);
    }
    Ok(())
}

/// Mod_Q3BSP_LoadLeafBrushes
///
/// # Safety
/// As xrs_q3load_models.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_leafbrushes(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let brush = &raw mut (*l.model).brush;
        let limit = (*brush).num_brushes;
        index_list(
            l, &*lump, &raw mut (*brush).data_leafbrushes, &raw mut (*brush).num_leafbrushes, limit,
            c"Mod_Q3BSP_LoadLeafBrushes: funny lump size in %s", c"Mod_Q3BSP_LoadLeafBrushes: invalid brush index %i (%i brushes)",
        )
    })
}

/// Mod_Q3BSP_LoadLeafFaces
///
/// # Safety
/// As xrs_q3load_models.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_leaffaces(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let brush = &raw mut (*l.model).brush;
        let limit = (*l.model).num_surfaces;
        index_list(
            l, &*lump, &raw mut (*brush).data_leafsurfaces, &raw mut (*brush).num_leafsurfaces, limit,
            c"Mod_Q3BSP_LoadLeafFaces: funny lump size in %s", c"Mod_Q3BSP_LoadLeafFaces: invalid face index %i (%i faces)",
        )
    })
}

/// Mod_Q3BSP_LoadLeafs
///
/// # Safety
/// As xrs_q3load_models, and the leaf brush and leaf face lists are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_leafs(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let records = l.records::<48>(&*lump, c"Mod_Q3BSP_LoadLeafs: funny lump size in %s")?;
        let brush = &raw mut (*l.model).brush;
        let count = records.len() as c_int;
        (*brush).data_leafs = l.alloc::<mleaf_s>(records.len());
        (*brush).num_leafs = count;
        let (num_surfaces, num_brushes) = ((*brush).num_leafsurfaces, (*brush).num_leafbrushes);
        for (out, r) in slice_mut((*brush).data_leafs, count).iter_mut().zip(records) {
            out.clusterindex = int(r, 0);
            out.areaindex = int(r, 4);
            // whole numbers in the file, and one unit larger each way
            out.mins = [8, 12, 16].map(|i| int(r, i) as f32 - 1.0);
            out.maxs = [20, 24, 28].map(|i| int(r, i) as f32 + 1.0);
            let (n, c) = (int(r, 32), int(r, 36));
            if !in_range(n, c, num_surfaces) {
                return number_error(c"Mod_Q3BSP_LoadLeafs: invalid leafsurface range %i : %i (%i leafsurfaces)", [n, n.wrapping_add(c), num_surfaces]);
            }
            out.firstleafsurface = (*brush).data_leafsurfaces.wrapping_add(n as usize);
            out.numleafsurfaces = c;
            let (n, c) = (int(r, 40), int(r, 44));
            if !in_range(n, c, num_brushes) {
                return number_error(c"Mod_Q3BSP_LoadLeafs: invalid leafbrush range %i : %i (%i leafbrushes)", [n, n.wrapping_add(c), num_brushes]);
            }
            out.firstleafbrush = (*brush).data_leafbrushes.wrapping_add(n as usize);
            out.numleafbrushes = c;
        }
        Ok(())
    })
}

/// How many nodes and leafs a walk down a tree of `num_nodes` nodes may visit. A tree has one more leaf than nodes. A
/// broken map can have nodes with several parents, or loops, where the C runs until the stack is full; here that is
/// an error once it takes many times longer than a tree would.
pub fn visit_limit(num_nodes: c_int) -> usize {
    num_nodes.max(0) as usize * 16 + 65536
}

pub fn runaway<T>() -> Result<T> {
    number_error(c"Mod_BSP_LoadNodes_RecursiveSetParent: runaway recursion", [])
}

/// The nodes and leafs under `root` in the order a recursion down the tree visits them, front (child 0) first. In
/// reverse, all children come before their parents. `visit` gets each one and its parent.
pub unsafe fn walk(root: *mut mnode_s, limit: usize, mut visit: impl FnMut(*mut mnode_s, *mut mnode_s)) -> Result {
    let mut waiting = Vec::with_capacity(64);
    let (mut node, mut parent) = (root, null_mut());
    for _ in 0..limit {
        visit(node, parent);
        if !(*node).plane.is_null() {
            waiting.push(((*node).children[1], node));
            (node, parent) = ((*node).children[0], node);
        } else {
            let Some(next) = waiting.pop() else { return Ok(()) };
            (node, parent) = next;
        }
    }
    runaway()
}

/// The part of Mod_BSP_LoadNodes_RecursiveSetParent for a leaf: the supercontents of all brushes and curved surfaces
/// in it, and whether it has such surfaces.
pub(crate) unsafe fn leaf_contents(l: &Loader, leaf: &mut mleaf_s) {
    let brush = &raw const (*l.model).brush;
    let mut contents = 0;
    for &b in slice(leaf.firstleafbrush, leaf.numleafbrushes) {
        contents |= (*(*(*brush).data_brushes.add(b as usize)).texture).supercontents;
    }
    for &s in slice(leaf.firstleafsurface, leaf.numleafsurfaces) {
        let surface = &*(*l.model).data_surfaces.add(s as usize);
        if surface.num_collisiontriangles != 0 {
            leaf.containscollisionsurfaces = 1;
            contents |= (*surface.texture).supercontents;
        }
    }
    leaf.combinedsupercontents = contents;
}

/// Mod_Q3BSP_LoadNodes: the nodes, with parents and supercontents (also of the leafs)
///
/// # Safety
/// As xrs_q3load_models, and the planes and leafs are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_nodes(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let records = l.records::<36>(&*lump, c"Mod_Q3BSP_LoadNodes: funny lump size in %s")?;
        if records.is_empty() {
            return map_error(c"Mod_Q3BSP_LoadNodes: missing BSP tree in %s");
        }
        let brush = &raw mut (*l.model).brush;
        let count = records.len() as c_int;
        let nodes: *mut mnode_s = l.alloc(records.len());
        (*brush).data_nodes = nodes;
        (*brush).num_nodes = count;
        let (num_planes, num_leafs) = ((*brush).num_planes, (*brush).num_leafs);
        for (i, r) in records.iter().enumerate() {
            let out = nodes.add(i);
            let n = int(r, 0);
            if n as u32 >= num_planes as u32 {
                return number_error(c"Mod_Q3BSP_LoadNodes: invalid planeindex %i (%i planes)", [n, num_planes]);
            }
            (*out).plane = (*brush).data_planes.add(n as usize);
            for j in 0..2 {
                let n = int(r, 4 + j * 4);
                (*out).children[j] = if n >= 0 {
                    if n >= count {
                        return number_error(c"Mod_Q3BSP_LoadNodes: invalid child node index %i (%i nodes)", [n, count]);
                    }
                    nodes.add(n as usize)
                } else {
                    let n = -1 - n;
                    if n >= num_leafs {
                        return number_error(c"Mod_Q3BSP_LoadNodes: invalid child leaf index %i (%i leafs)", [n, num_leafs]);
                    }
                    (*brush).data_leafs.add(n as usize) as *mut mnode_s
                };
            }
            // unlike the leafs', the bounds grow before they become floats
            (*out).mins = [12, 16, 20].map(|i| int(r, i).wrapping_sub(1) as f32);
            (*out).maxs = [24, 28, 32].map(|i| int(r, i).wrapping_add(1) as f32);
        }

        // set the parent pointers; the contents need the children done first, so nodes wait for the way back
        let mut order = Vec::with_capacity(records.len());
        walk(nodes, visit_limit(count), |node, parent| {
            (*node).parent = parent;
            if (*node).plane.is_null() {
                leaf_contents(l, &mut *(node as *mut mleaf_s));
            } else {
                order.push(node);
            }
        })?;
        for &node in order.iter().rev() {
            let [a, b] = (*node).children;
            (*node).combinedsupercontents = (*a).combinedsupercontents | (*b).combinedsupercontents;
        }
        Ok(())
    })
}

/// Mod_Q3BSP_RecursiveFindNumLeafs: how many leafs there are up to the last one the tree uses
///
/// # Safety
/// The nodes are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_findnumleafs(loader: *const Loader) {
    (*loader).run(|l| {
        let brush = &raw mut (*l.model).brush;
        let mut last = (*brush).data_leafs as *mut mnode_s;
        walk((*brush).data_nodes, visit_limit((*brush).num_nodes), |node, _| {
            if (*node).plane.is_null() && last < node {
                last = node;
            }
        })?;
        (*brush).num_leafs = (last as *mut mleaf_s).offset_from((*brush).data_leafs) as c_int + 1;
        Ok(())
    })
}

/// Mod_Q3BSP_LoadPVS: for each cluster of leafs, which others can be seen from there
///
/// The C computes the size in an int; one that doesn't fit, or a negative number of clusters, is an error here.
/// Leafs in a cluster that the table doesn't have get none (-1), as the C reads out of bounds for them later.
///
/// # Safety
/// As xrs_q3load_models, and the leafs are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_pvs(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let brush = &raw mut (*l.model).brush;
        let leafs = slice_mut((*brush).data_leafs, (*brush).num_leafs);
        let toolarge = c"Mod_Q3BSP_LoadPVS: too many clusters (%i)";
        let data = l.lump(&*lump);
        if data.is_empty() {
            // unvised maps often have cluster indices even without pvs, so check leafs to find real number of
            // clusters; everything sees everything
            let last = leafs.iter().fold(0, |n, leaf| n.max(leaf.clusterindex));
            let clusters = last as usize + 1;
            let bytes = clusters.div_ceil(8);
            if clusters * bytes > c_int::MAX as usize {
                return number_error(toolarge, [last]);
            }
            (*brush).num_pvsclusters = clusters as c_int;
            (*brush).num_pvsclusterbytes = bytes as c_int;
            (*brush).data_pvsclusters = l.alloc(clusters * bytes);
            core::ptr::write_bytes((*brush).data_pvsclusters, 0xff, clusters * bytes);
            return Ok(());
        }
        let Some((header, chains)) = data.split_first_chunk::<8>().filter(|(_, chains)| !chains.is_empty()) else {
            return map_error(c"Mod_Q3BSP_LoadPVS: funny lump size in %s");
        };
        let (clusters, bytes) = (int(header, 0), int(header, 4));
        (*brush).num_pvsclusters = clusters;
        (*brush).num_pvsclusterbytes = bytes;
        if (bytes as i64) < (clusters as i64 + 7) / 8 {
            return number_error(c"Mod_Q3BSP_LoadPVS: (chainlength = %i) < ((numclusters = %i) + 7) / 8", [bytes, clusters]);
        }
        if clusters < 0 || bytes < 0 {
            return map_error(c"Mod_Q3BSP_LoadPVS: funny lump size in %s");
        }
        let Some(chains) = chains.get(..clusters as usize * bytes as usize) else {
            return number_error(
                c"Mod_Q3BSP_LoadPVS: lump too small ((numclusters = %i) * (chainlength = %i) + sizeof(q3dpvs_t) == %i bytes, lump is %i bytes)",
                [clusters, bytes, clusters.wrapping_mul(bytes).wrapping_add(8), data.len() as c_int],
            );
        };
        (*brush).data_pvsclusters = l.alloc(chains.len());
        slice_mut((*brush).data_pvsclusters, chains.len() as c_int).copy_from_slice(chains);

        let mut outside = 0;
        for leaf in leafs {
            if leaf.clusterindex >= clusters {
                leaf.clusterindex = -1;
                outside += 1;
            }
        }
        if outside > 0 {
            (l.printf)(c"^3Mod_Q3BSP_LoadPVS: %i leafs are in clusters that don't exist (%i clusters), ignoring them\n".as_ptr(), outside, clusters);
        }
        Ok(())
    })
}
