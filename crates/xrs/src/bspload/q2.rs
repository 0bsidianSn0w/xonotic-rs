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

//! The lumps of Quake 2 maps that differ from Quake's.

use super::q1::{decompress_vis, index_list};
use super::tree::{check_nodes, node_or_leaf, set_parents};
use super::{long_at, records, short, ushort, whole};
use crate::q3load::geometry::MAXPLANES;
use crate::q3load::lump::*;
use crate::sys::{colplanef_s, colplanef_s__bindgen_ty_1, mleaf_s, mnode_s, mtexinfo_s, q3mbrush_s, q3mbrushside_s, texture_s};
use core::ffi::{c_char, c_int, c_uchar, CStr};
use core::mem::MaybeUninit;
use core::ptr::null_mut;
use std::collections::HashMap;

/// Mod_Q2BSP_LoadVisibility
///
/// Errors that the C doesn't have: a number of clusters that the lump has no offsets for, or whose table doesn't fit
/// an int. An offset outside of the lump is one at its end.
///
/// # Safety
/// `loader` valid, for the lump.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_visibility(loader: *const Loader) {
    (*loader).run(|l| {
        let data = whole(l);
        let brush = &raw mut (*l.model).brush;
        (*l.model).brushq1.num_compressedpvs = 0;
        (*l.model).brushq1.data_compressedpvs = null_mut();
        ((*brush).num_pvsclusters, (*brush).num_pvsclusterbytes, (*brush).data_pvsclusters) = (0, 0, null_mut());
        if data.is_empty() {
            return Ok(());
        }
        let clusters = long_at(data, 0);
        let bytes = (clusters as i64 + 7) >> 3;
        if clusters < 0 || clusters as i64 * 8 + 4 > data.len() as i64 || clusters as i64 * bytes > c_int::MAX as i64 {
            return number_error(c"Mod_Q2BSP_LoadVisibility: invalid number of clusters (%i)", [clusters]);
        }
        (*brush).num_pvsclusters = clusters;
        (*brush).num_pvsclusterbytes = bytes as c_int;
        let size = clusters as usize * bytes as usize;
        (*brush).data_pvsclusters = l.alloc(size);
        let table = slice_mut((*brush).data_pvsclusters, size as c_int);
        for (i, row) in table.chunks_exact_mut((bytes as usize).max(1)).enumerate() {
            // (the second offset of each is for sound)
            let at = long_at(data, 4 + i * 8);
            decompress_vis(l, usize::try_from(at).ok().and_then(|at| data.get(at..)).unwrap_or(&[]), row);
        }
        Ok(())
    })
}

/// Mod_Q2BSP_LoadNodes
///
/// Errors that the C doesn't have: planes that don't exist, no leafs, and nodes that are no tree.
///
/// # Safety
/// `loader` valid, for the lump; the planes, faces, brushes and leafs are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_nodes(loader: *const Loader) {
    (*loader).run(|l| {
        let records = records::<28>(l, c"Mod_Q2BSP_LoadNodes: funny lump size in %s")?;
        let brush = &raw mut (*l.model).brush;
        if records.is_empty() {
            return map_error(c"Mod_Q2BSP_LoadNodes: missing BSP tree in %s");
        }
        if (*brush).num_leafs <= 0 {
            return map_error(c"Mod_Q2BSP_LoadNodes: no leafs in %s");
        }
        (*brush).data_nodes = l.alloc::<mnode_s>(records.len());
        (*brush).num_nodes = records.len() as c_int;
        let (num_planes, num_surfaces) = ((*brush).num_planes, (*l.model).num_surfaces);
        let (num_nodes, num_leafs) = ((*brush).num_nodes, (*brush).num_leafs);
        for (i, r) in records.iter().enumerate() {
            let out = (*brush).data_nodes.add(i);
            let n = int(r, 0);
            if n as u32 >= num_planes as u32 {
                return number_error(c"Mod_Q2BSP_LoadNodes: invalid plane index %i (file has only %i planes)", [n, num_planes]);
            }
            (*out).plane = (*brush).data_planes.add(n as usize);
            (*out).mins = [12, 14, 16].map(|i| short(r, i) as f32);
            (*out).maxs = [18, 20, 22].map(|i| short(r, i) as f32);
            let (first, count) = (ushort(r, 24), ushort(r, 26));
            if in_range(first, count, num_surfaces) {
                ((*out).firstsurface, (*out).numsurfaces) = (first as u32, count as u32);
            } else {
                let format = c"Mod_Q2BSP_LoadNodes: invalid surface index range %i+%i (file has only %i surfaces)\n";
                (l.printf)(format.as_ptr(), first, count, num_surfaces);
            }
            (*out).children = [int(r, 4), int(r, 8)].map(|n| {
                node_or_leaf(l, n, |node, n| {
                    if node {
                        (l.printf)(c"Mod_Q2BSP_LoadNodes: invalid node index %i (file has only %i nodes)\n".as_ptr(), n, num_nodes);
                    } else {
                        (l.printf)(c"Mod_Q2BSP_LoadNodes: invalid leaf index %i (file has only %i leafs)\n".as_ptr(), n, num_leafs);
                    }
                })
            });
        }
        check_nodes(l, core::iter::empty())?;
        set_parents(l, (*brush).data_nodes, |_| ())
    })
}

/// The first part of Mod_Q2BSP_LoadTexinfo: the texture coordinates, and which texture each uses. There is one for
/// each different name, flags and value; `first` gets the number of the texture info that has it first, for up to
/// `max` textures. Returns how many there are; the C makes them. What comes after that uses the first texture.
///
/// # Safety
/// `loader` valid, for the lump; `first` has room for `max`.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_texinfo(loader: *const Loader, first: *mut c_int, max: c_int) -> c_int {
    let mut number = 0;
    (*loader).run(|l| {
        let records = records::<76>(l, c"Mod_Q2BSP_LoadTexinfo: funny lump size in %s")?;
        let q1 = &raw mut (*l.model).brushq1;
        (*q1).texinfo = l.alloc::<mtexinfo_s>(records.len());
        (*q1).numtexinfo = records.len() as c_int;
        let mut known: HashMap<(&[u8], c_int, c_int), c_int> = HashMap::new();
        for (i, (out, r)) in slice_mut((*q1).texinfo, (*q1).numtexinfo).iter_mut().zip(records).enumerate() {
            out.vecs = core::array::from_fn(|k| core::array::from_fn(|j| float(r, k * 16 + j * 4)));
            (out.q2flags, out.q2value) = (int(r, 32), int(r, 36));
            for (o, &c) in out.q2texture[..31].iter_mut().zip(&r[40..]) {
                *o = c as c_char;
            }
            out.q2nexttexinfo = int(r, 72);
            let name = r[40..71].split(|&c| c == 0).next().unwrap_or(&[]);
            let key = (name, out.q2flags, out.q2value);
            out.textureindex = match known.get(&key) {
                Some(&t) => t,
                None if number < max => {
                    known.insert(key, number);
                    *first.add(number as usize) = i as c_int;
                    number += 1;
                    number - 1
                }
                // xrs_q2bsp_animations tells about this one
                None => max,
            };
        }
        Ok(())
    });
    number
}

/// The last part of Mod_Q2BSP_LoadTexinfo: the frames of animated textures. Each texture info says which one is next.
/// If that one doesn't exist, the animation ends; the C reads out of bounds.
///
/// # Safety
/// `loader` valid, xrs_q2bsp_texinfo was called with `max`, and the textures are made.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_animations(loader: *const Loader, max: c_int) {
    let l = &*loader;
    let textures = (*l.model).data_textures;
    let infos = slice_mut((*l.model).brushq1.texinfo, (*l.model).brushq1.numtexinfo);
    for info in infos.iter_mut().filter(|info| info.textureindex >= max) {
        (l.printf)(c"Mod_Q2BSP_LoadTexinfo: max textures reached (%i)\n".as_ptr(), max);
        info.textureindex = 0;
    }
    for (i, info) in infos.iter().enumerate() {
        let t = textures.add(info.textureindex as usize);
        (*t).currentframe = t; // the array has moved since it was set
        // not animated, or part of a sequence that's done
        if info.q2nexttexinfo == 0 || (*t).animated != 0 {
            continue;
        }
        let mut frames = [null_mut(); 10];
        let mut count = 0;
        let mut j = i;
        while count < frames.len() {
            let Some(next) = infos.get(j) else { break };
            // detect looping and stop there
            if count > 0 && next.textureindex == info.textureindex {
                break;
            }
            frames[count] = textures.add(next.textureindex as usize);
            count += 1;
            // (negative at the end)
            j = next.q2nexttexinfo as usize;
        }
        // Write the sequence to all textures in it. If the start of a sequence comes later than the rest, this
        // overwrites what the rest had.
        (*t).anim_total[1] = 0;
        for &frame in &frames[..count] {
            (*frame).animated = 2;
            (*frame).anim_total[0] = count as c_int;
            (&mut (*frame).anim_frames[0])[..count].copy_from_slice(&frames[..count]);
        }
    }
}

/// Mod_Q2BSP_LoadLeafs
///
/// # Safety
/// `loader` valid, for the lump; the leaf faces, the leaf brushes and the visibility are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_leafs(loader: *const Loader) {
    (*loader).run(|l| {
        let records = records::<28>(l, c"Mod_Q2BSP_LoadLeafs: funny lump size in %s")?;
        let brush = &raw mut (*l.model).brush;
        (*brush).data_leafs = l.alloc::<mleaf_s>(records.len());
        (*brush).num_leafs = records.len() as c_int;
        let zero: c_int = 0;
        for (out, r) in slice_mut((*brush).data_leafs, (*brush).num_leafs).iter_mut().zip(records) {
            out.contents = int(r, 0);
            (out.clusterindex, out.areaindex) = (short(r, 4), short(r, 6));
            out.mins = [8, 10, 12].map(|i| short(r, i) as f32);
            out.maxs = [14, 16, 18].map(|i| short(r, i) as f32);
            if out.clusterindex >= (*brush).num_pvsclusters {
                (l.printf)(c"Mod_Q2BSP_LoadLeafs: invalid clusterindex\n".as_ptr());
                out.clusterindex = -1;
            }
            let (first, count, limit) = (ushort(r, 20), ushort(r, 22), (*brush).num_leafsurfaces);
            if in_range(first, count, limit) {
                out.firstleafsurface = (*brush).data_leafsurfaces.wrapping_add(first as usize);
                out.numleafsurfaces = count;
            } else {
                (l.printf)(c"Mod_Q2BSP_LoadLeafs: invalid leafsurface range %i:%i outside range %i:%i\n".as_ptr(), first, first + count, zero, limit);
            }
            let (first, count, limit) = (ushort(r, 24), ushort(r, 26), (*brush).num_leafbrushes);
            if in_range(first, count, limit) {
                out.firstleafbrush = (*brush).data_leafbrushes.wrapping_add(first as usize);
                out.numleafbrushes = count;
            } else {
                (l.printf)(c"Mod_Q2BSP_LoadLeafs: invalid leafbrush range %i:%i outside range %i:%i\n".as_ptr(), first, first + count, zero, limit);
            }
        }
        Ok(())
    })
}

/// Mod_Q2BSP_LoadLeafBrushes
///
/// # Safety
/// `loader` valid, for the lump; the brushes are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_leafbrushes(loader: *const Loader) {
    (*loader).run(|l| {
        let records = records::<2>(l, c"Mod_Q2BSP_LoadLeafBrushes: funny lump size in %s")?;
        let brush = &raw mut (*l.model).brush;
        let limit = (*brush).num_brushes;
        // (the wrong name is the C's)
        let bad = c"Mod_Q1BSP_LoadLeafBrushes: bad brush number";
        index_list(l, records, |r| ushort(r, 0), &raw mut (*brush).data_leafbrushes, &raw mut (*brush).num_leafbrushes, limit, bad)
    })
}

/// Mod_Q2BSP_LoadBrushSides. Those without a texture get `solid` until the brushes are loaded.
///
/// # Safety
/// `loader` valid, for the lump; the planes and textures are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_brushsides(loader: *const Loader, solid: *mut texture_s) {
    (*loader).run(|l| {
        let records = records::<4>(l, c"Mod_Q2BSP_LoadBrushSides: funny lump size in %s")?;
        let brush = &raw mut (*l.model).brush;
        (*brush).data_brushsides = l.alloc::<q3mbrushside_s>(records.len());
        (*brush).num_brushsides = records.len() as c_int;
        let infos = slice((*l.model).brushq1.texinfo, (*l.model).brushq1.numtexinfo);
        for (out, r) in slice_mut((*brush).data_brushsides, (*brush).num_brushsides).iter_mut().zip(records) {
            let (n, limit) = (ushort(r, 0), (*brush).num_planes);
            if n >= limit {
                return number_error(c"Mod_Q2BSP_LoadBrushSides: invalid planeindex %i (%i planes)", [n, limit]);
            }
            out.plane = (*brush).data_planes.add(n as usize);
            let n = short(r, 2);
            out.texture = if n < 0 {
                solid
            } else {
                let Some(info) = infos.get(n as usize) else {
                    return number_error(c"Mod_Q2BSP_LoadBrushSides: invalid texinfo index %i (%i texinfos)", [n, infos.len() as c_int]);
                };
                (*l.model).data_textures.add(info.textureindex as usize)
            };
        }
        Ok(())
    })
}

/// Mod_Q2BSP_LoadBrushes: the brushes, and a collision brush built from the planes of each
///
/// A brush here has contents but no texture, and its sides may not have one, but traces must be able to report one.
/// So a brush gets the texture of a side with the same contents, or a new one, and its sides without texture get
/// the same.
///
/// A negative number of sides is an error, which it isn't in the C.
///
/// # Safety
/// `loader` valid, for the lump; the brush sides are loaded, with the same `solid`.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_brushes(loader: *const Loader, solid: *const texture_s) {
    (*loader).run(|l| {
        let records = records::<12>(l, c"Mod_Q2BSP_LoadBrushes: funny lump size in %s")?;
        let pool = (*l.model).mempool;
        let brush = &raw mut (*l.model).brush;
        (*brush).data_brushes = l.alloc::<q3mbrush_s>(records.len());
        (*brush).num_brushes = records.len() as c_int;
        let num_sides = (*brush).num_brushsides;
        // Mod_Q2BSP_SuperContentsFromNativeContents
        let Some(native) = (*brush).SuperContentsFromNativeContents else { return Ok(()) };
        let mut planes = [const { MaybeUninit::<colplanef_s>::uninit() }; MAXPLANES];
        let (mut missing, mut created): (c_int, c_int) = (0, 0);
        for (i, r) in records.iter().enumerate() {
            let (first, count) = (int(r, 0), int(r, 4));
            if count < 0 || !in_range(first, count, num_sides) {
                // (the wrong name is the C's)
                return number_error(c"Mod_Q3BSP_LoadBrushes: invalid brushside range %i : %i (%i brushsides)", [first, first.wrapping_add(count), num_sides]);
            }
            let supercontents = (native)(int(r, 8));
            let firstside = (*brush).data_brushsides.wrapping_add(first as usize);
            let sides = slice_mut(firstside, count);

            let bare = |side: &q3mbrushside_s| core::ptr::eq(side.texture, solid);
            let same = sides.iter().rev().find(|side| !bare(side) && (*side.texture).supercontents == supercontents);
            let mut texture = same.map_or(null_mut(), |side| side.texture);
            if texture.is_null() || sides.iter().any(bare) {
                missing += 1;
                if texture.is_null() {
                    texture = l.alloc::<texture_s>(1);
                    for (o, c) in (*texture).name.iter_mut().zip(b"brushcollision".iter().copied().chain(created.to_string().bytes())) {
                        *o = c as c_char;
                    }
                    (*texture).supercontents = supercontents;
                    created += 1;
                }
                for side in sides.iter_mut().filter(|side| bare(side)) {
                    side.texture = texture;
                }
            }

            let mut surfaceflags = 0;
            for (out, side) in planes.iter_mut().zip(&*sides) {
                let flags = (*side.texture).surfaceflags;
                out.write(colplanef_s {
                    texture: side.texture,
                    q3surfaceflags: flags,
                    __bindgen_anon_1: colplanef_s__bindgen_ty_1 { normal_and_dist: (*side.plane).__bindgen_anon_1.normal_and_dist },
                });
                surfaceflags |= flags;
            }
            let colbrushf = (l.newbrush)(pool, count, planes.as_ptr() as *const colplanef_s, (*texture).supercontents, surfaceflags, texture, 1);
            *(*brush).data_brushes.add(i) = q3mbrush_s { colbrushf, numbrushsides: count, firstbrushside: firstside, texture };

            // this whole loop can take a while (e.g. on redstarrepublic4)
            (l.keepalive)();
        }
        if created != 0 {
            const FORMAT: &CStr = c"Mod_Q2BSP_LoadBrushes: %i brushes own sides that lack textures or have differing contents from the brush, %i textures have been created to describe these contents.\n";
            (l.dprintf)(FORMAT.as_ptr(), missing, created);
        }
        Ok(())
    })
}

/// Mod_Q2BSP_LoadLighting
///
/// # Safety
/// `loader` valid, for the lump.
#[no_mangle]
pub unsafe extern "C" fn xrs_q2bsp_lighting(loader: *const Loader) {
    (*loader).run(|l| {
        let data = whole(l);
        (*l.model).brushq1.lightdata = l.alloc::<c_uchar>(data.len());
        slice_mut((*l.model).brushq1.lightdata, data.len() as c_int).copy_from_slice(data);
        Ok(())
    })
}
