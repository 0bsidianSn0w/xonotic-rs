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

//! The lumps of Quake 1, Half-Life, BSP2 and 2PSB maps, some of which Quake 2 has, too. (The faces are in `faces`,
//! the submodels in `submodels`, the textures in `textures`.)
//!
//! In BSP2, most numbers have 32 instead of 16 bits. In 2PSB (rmqe) the bounds of nodes and leafs still have 16.

use super::tree::{check, check_nodes, node_or_leaf, set_parents};
use super::{long_at, records, short, ushort, whole};
use crate::q3load::geometry::plane;
use crate::q3load::lump::*;
use crate::sys::{hull_s, mclipnode_s, medge_s, mleaf_s, mnode_s, mtexinfo_s};
use core::ffi::{c_int, c_uchar, CStr};

const CONTENTS_EMPTY: c_int = -1;
const CONTENTS_WATER: c_int = -3;
const CONTENTS_SLIME: c_int = -4;
/// use the texture for water if there is none, and no lightmap
const TEX_SPECIAL: c_int = 1;

/// Mod_Q1BSP_LoadVertexes
///
/// # Safety
/// `loader` valid, for the lump.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_vertexes(loader: *const Loader) {
    (*loader).run(|l| {
        let records = records::<12>(l, c"Mod_Q1BSP_LoadVertexes: funny lump size in %s")?;
        let q1 = &raw mut (*l.model).brushq1;
        (*q1).vertexes = l.alloc(records.len());
        (*q1).numvertexes = records.len() as c_int;
        for (out, r) in slice_mut((*q1).vertexes, (*q1).numvertexes).iter_mut().zip(records) {
            out.position = [float(r, 0), float(r, 4), float(r, 8)];
        }
        Ok(())
    })
}

/// Mod_Q1BSP_LoadEdges
///
/// The C lets vertex numbers with the highest bit set through (only BSP2 can have them). They are invalid here.
///
/// # Safety
/// `loader` valid, for the lump; the vertexes are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_edges(loader: *const Loader) {
    (*loader).run(|l| {
        let funnysize = c"Mod_Q1BSP_LoadEdges: funny lump size in %s";
        if (*l.model).brush.isbsp2 {
            edges(l, records::<8>(l, funnysize)?, |r| [int(r, 0) as u32, int(r, 4) as u32])
        } else {
            edges(l, records::<4>(l, funnysize)?, |r| [ushort(r, 0) as u32, ushort(r, 2) as u32])
        }
    })
}

unsafe fn edges<const N: usize>(l: &Loader, records: &[[u8; N]], read: impl Fn(&[u8; N]) -> [u32; 2]) -> Result {
    let q1 = &raw mut (*l.model).brushq1;
    (*q1).edges = l.alloc::<medge_s>(records.len());
    (*q1).numedges = records.len() as c_int;
    let limit = (*q1).numvertexes;
    for (i, (out, r)) in slice_mut((*q1).edges, (*q1).numedges).iter_mut().zip(records).enumerate() {
        out.v = read(r);
        if out.v[0].max(out.v[1]) >= limit as u32 {
            let format = c"Mod_Q1BSP_LoadEdges: %s has invalid vertex indices in edge %i (vertices %i %i >= numvertices %i)\n";
            (l.printf)(format.as_ptr(), l.name(), i as c_int, out.v[0], out.v[1], limit);
            if limit == 0 {
                return map_error(c"Mod_Q1BSP_LoadEdges: %s has edges but no vertexes, cannot fix\n");
            }
            out.v = [0, 0];
        }
    }
    Ok(())
}

/// Mod_Q1BSP_LoadSurfedges. The faces check the numbers.
///
/// # Safety
/// `loader` valid, for the lump.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_surfedges(loader: *const Loader) {
    (*loader).run(|l| {
        let records = records::<4>(l, c"Mod_Q1BSP_LoadSurfedges: funny lump size in %s")?;
        let q1 = &raw mut (*l.model).brushq1;
        (*q1).surfedges = l.alloc(records.len());
        (*q1).numsurfedges = records.len() as c_int;
        for (out, r) in slice_mut((*q1).surfedges, (*q1).numsurfedges).iter_mut().zip(records) {
            *out = int(r, 0);
        }
        Ok(())
    })
}

/// Mod_Q1BSP_LoadPlanes. The type in the file isn't used, PlaneClassify finds it.
///
/// # Safety
/// `loader` valid, for the lump.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_planes(loader: *const Loader) {
    (*loader).run(|l| {
        let records = records::<20>(l, c"Mod_Q1BSP_LoadPlanes: funny lump size in %s")?;
        let brush = &raw mut (*l.model).brush;
        (*brush).data_planes = l.alloc(records.len());
        (*brush).num_planes = records.len() as c_int;
        for (out, r) in slice_mut((*brush).data_planes, (*brush).num_planes).iter_mut().zip(records) {
            *out = plane([float(r, 0), float(r, 4), float(r, 8), float(r, 12)]);
        }
        Ok(())
    })
}

/// Mod_Q1BSP_LoadTexinfo
///
/// # Safety
/// `loader` valid, for the lump; the textures are loaded, at least two.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_texinfo(loader: *const Loader) {
    (*loader).run(|l| {
        let records = records::<40>(l, c"Mod_Q1BSP_LoadTexinfo: funny lump size in %s")?;
        let q1 = &raw mut (*l.model).brushq1;
        (*q1).texinfo = l.alloc::<mtexinfo_s>(records.len());
        (*q1).numtexinfo = records.len() as c_int;
        let num_textures = (*l.model).num_textures;
        for (out, r) in slice_mut((*q1).texinfo, (*q1).numtexinfo).iter_mut().zip(records) {
            out.vecs = core::array::from_fn(|k| core::array::from_fn(|j| float(r, k * 16 + j * 4)));
            let miptex = int(r, 32);
            out.q1flags = int(r, 36);
            out.textureindex = if miptex as u32 >= num_textures as u32 {
                (l.printf)(c"error in model \"%s\": invalid miptex index %i(of %i)\n".as_ptr(), l.name(), miptex, num_textures);
                // the last two textures are for water and walls without a valid one
                num_textures - if out.q1flags & TEX_SPECIAL != 0 { 1 } else { 2 }
            } else {
                miptex
            };
        }
        Ok(())
    })
}

/// The parts of Mod_Q1BSP_LoadLighting that use the lump: Half-Life has colored light, Quake has white light (if there
/// was no .lit file).
///
/// The C halves the light of Half-Life in the file as well, but nothing reads that again.
///
/// # Safety
/// `loader` valid, for the lump.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_lighting(loader: *const Loader) {
    (*loader).run(|l| {
        let data = whole(l);
        let q1 = &raw mut (*l.model).brushq1;
        if (*l.model).brush.ishlbsp {
            (*q1).lightdata = l.alloc::<c_uchar>(data.len());
            for (out, &d) in slice_mut((*q1).lightdata, data.len() as c_int).iter_mut().zip(data) {
                *out = d >> 1;
            }
        } else if !data.is_empty() {
            let out = l.alloc::<[c_uchar; 3]>(data.len());
            (*q1).lightdata = out as *mut c_uchar;
            for (out, &d) in slice_mut(out, data.len() as c_int).iter_mut().zip(data) {
                *out = [d; 3];
            }
        }
        Ok(())
    })
}

/// Mod_Q1BSP_LoadLeaffaces
///
/// # Safety
/// `loader` valid, for the lump; the faces are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_leaffaces(loader: *const Loader) {
    (*loader).run(|l| {
        let funnysize = c"Mod_Q1BSP_LoadLeaffaces: funny lump size in %s";
        let brush = &raw mut (*l.model).brush;
        let (data, num) = (&raw mut (*brush).data_leafsurfaces, &raw mut (*brush).num_leafsurfaces);
        let (limit, bad) = ((*l.model).num_surfaces, c"Mod_Q1BSP_LoadLeaffaces: bad surface number");
        if (*brush).isbsp2 {
            index_list(l, records::<4>(l, funnysize)?, |r| int(r, 0), data, num, limit, bad)
        } else {
            index_list(l, records::<2>(l, funnysize)?, |r| ushort(r, 0), data, num, limit, bad)
        }
    })
}

/// A list of numbers below `limit`: stores it at `data` and `num`, or gives the `bad` error.
pub(super) unsafe fn index_list<const N: usize>(l: &Loader, records: &[[u8; N]], read: impl Fn(&[u8; N]) -> c_int, data: *mut *mut c_int, num: *mut c_int, limit: c_int, bad: &'static CStr) -> Result {
    *data = l.alloc(records.len());
    *num = records.len() as c_int;
    let mut valid = true;
    for (out, r) in slice_mut(*data, *num).iter_mut().zip(records) {
        *out = read(r);
        // (negative numbers are large ones here)
        valid &= (*out as u32) < limit as u32;
    }
    if valid { Ok(()) } else { number_error(bad, []) }
}

/// Mod_BSP_DecompressVis: a row of the visibility table, where a zero has the number of zeros after it. What is
/// missing stays as it was.
pub(super) unsafe fn decompress_vis(l: &Loader, input: &[u8], out: &mut [u8]) {
    let size = out.len();
    let complain = |format: &'static CStr, done: usize| (l.printf)(format.as_ptr(), l.name(), done as c_int, size as c_int);
    let mut input = input.iter();
    let mut done = 0;
    while done < size {
        match input.next() {
            None => return complain(c"Mod_BSP_DecompressVis: input underrun on model \"%s\" (decompressed %i of %i output bytes)\n", done),
            Some(0) => {
                let Some(&zeros) = input.next() else {
                    return complain(c"Mod_BSP_DecompressVis: input underrun (during zero-run) on model \"%s\" (decompressed %i of %i output bytes)\n", done);
                };
                let rest = &mut out[done..];
                let run = rest.len().min(zeros as usize);
                rest[..run].fill(0);
                done += run;
                if run < zeros as usize {
                    return complain(c"Mod_BSP_DecompressVis: output overrun on model \"%s\" (decompressed %i of %i output bytes)\n", done);
                }
            }
            Some(&c) => {
                out[done] = c;
                done += 1;
            }
        }
    }
}

/// the end of a leaf or node record: bounds and a range of surfaces
struct Extent {
    mins: [f32; 3],
    maxs: [f32; 3],
    first: c_int,
    count: c_int,
}

/// bounds in shorts, range in unsigned shorts
fn extent<const N: usize>(r: &[u8; N], at: usize) -> Extent {
    let bounds = |at: usize| core::array::from_fn(|i| short(r, at + i * 2) as f32);
    Extent { mins: bounds(at), maxs: bounds(at + 6), first: ushort(r, at + 12), count: ushort(r, at + 14) }
}

/// 2PSB: bounds in shorts, range in ints
fn extent_rmqe<const N: usize>(r: &[u8; N], at: usize) -> Extent {
    let bounds = |at: usize| core::array::from_fn(|i| short(r, at + i * 2) as f32);
    Extent { mins: bounds(at), maxs: bounds(at + 6), first: int(r, at + 12), count: int(r, at + 16) }
}

/// BSP2: bounds in floats, range in ints
fn extent_bsp2<const N: usize>(r: &[u8; N], at: usize) -> Extent {
    let bounds = |at: usize| core::array::from_fn(|i| float(r, at + i * 4));
    Extent { mins: bounds(at), maxs: bounds(at + 12), first: int(r, at + 24), count: int(r, at + 28) }
}

/// Mod_Q1BSP_LoadLeafs, with the visibility table
///
/// Errors that the C doesn't have: a map without submodels (which say how many leafs there are), and a number of
/// leafs whose visibility table has more bytes than fit an int, or less than none.
///
/// # Safety
/// `loader` valid, for the lump; the leaf faces, the compressed visibility and the submodels are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_leafs(loader: *const Loader) {
    (*loader).run(|l| {
        let funnysize = c"Mod_Q1BSP_LoadLeafs: funny lump size in %s";
        let brush = &raw const (*l.model).brush;
        if (*brush).isbsp2rmqe {
            leafs(l, records::<32>(l, funnysize)?, |r| extent_rmqe(r, 8))
        } else if (*brush).isbsp2 {
            leafs(l, records::<44>(l, funnysize)?, |r| extent_bsp2(r, 8))
        } else {
            leafs(l, records::<28>(l, funnysize)?, |r| extent(r, 8))
        }
    })
}

unsafe fn leafs<const N: usize>(l: &Loader, records: &[[u8; N]], read: impl Fn(&[u8; N]) -> Extent) -> Result {
    let (brush, q1) = (&raw mut (*l.model).brush, &raw const (*l.model).brushq1);
    if (*brush).numsubmodels <= 0 {
        return map_error(c"Mod_Q1BSP_LoadLeafs: no submodels in %s");
    }
    let clusters = (*(*q1).submodels).visleafs;
    let bytes = (clusters as i64 + 7) >> 3;
    if clusters < 0 || clusters as i64 * bytes > c_int::MAX as i64 {
        return number_error(c"Mod_Q1BSP_LoadLeafs: invalid number of visible leafs (%i)", [clusters]);
    }
    (*brush).data_leafs = l.alloc::<mleaf_s>(records.len());
    (*brush).num_leafs = records.len() as c_int;
    (*brush).num_pvsclusters = clusters;
    (*brush).num_pvsclusterbytes = bytes as c_int;
    let (rowsize, tablesize) = (bytes as usize, clusters as usize * bytes as usize);
    (*brush).data_pvsclusters = l.alloc(tablesize);
    let table = slice_mut((*brush).data_pvsclusters, tablesize as c_int);
    // a leaf without a row sees everything
    table.fill(0xff);
    let compressed = slice((*q1).data_compressedpvs, (*q1).num_compressedpvs);
    let num_leafsurfaces = (*brush).num_leafsurfaces;

    for (i, (out, r)) in slice_mut((*brush).data_leafs, records.len() as c_int).iter_mut().zip(records).enumerate() {
        out.contents = int(r, 0);
        // leaf 0 is the solid one, and only those of the world have a cluster
        let cluster = i as c_int - 1;
        out.clusterindex = if cluster >= clusters { -1 } else { cluster };
        let visofs = int(r, 4);
        if visofs >= 0 && out.clusterindex >= 0 {
            match compressed.get(visofs as usize..) {
                Some(row) if !row.is_empty() => decompress_vis(l, row, &mut table[cluster as usize * rowsize..][..rowsize]),
                _ => (l.printf)(c"Mod_Q1BSP_LoadLeafs: invalid visofs\n".as_ptr()),
            }
        }
        let e = read(r);
        (out.mins, out.maxs) = (e.mins, e.maxs);
        // (BSP2 has room for negative numbers, which the C accepts, with a pointer to nowhere)
        if e.count >= 0 && in_range(e.first, e.count, num_leafsurfaces) {
            out.firstleafsurface = (*brush).data_leafsurfaces.wrapping_add(e.first as usize);
            out.numleafsurfaces = e.count;
        } else {
            let format = c"Mod_Q1BSP_LoadLeafs: invalid leafsurface range %i:%i outside range %i:%i\n";
            (l.printf)(format.as_ptr(), e.first, e.first.wrapping_add(e.count), 0 as c_int, num_leafsurfaces);
        }
        out.ambient_sound_level.copy_from_slice(&r[N - 4..]);
    }
    Ok(())
}

/// Mod_Q1BSP_LoadNodes
///
/// Errors that the C doesn't have: planes and surfaces that don't exist, no leafs, and nodes that are no tree.
///
/// # Safety
/// `loader` valid, for the lump; the planes, faces and leafs are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_nodes(loader: *const Loader) {
    (*loader).run(|l| {
        let funnysize = c"Mod_Q1BSP_LoadNodes: funny lump size in %s";
        let brush = &raw const (*l.model).brush;
        let children = |r: &[u8]| [long_at(r, 4), long_at(r, 8)];
        if (*brush).isbsp2rmqe {
            nodes(l, records::<32>(l, funnysize)?, |r| (children(r), extent_rmqe(r, 12)))
        } else if (*brush).isbsp2 {
            nodes(l, records::<44>(l, funnysize)?, |r| (children(r), extent_bsp2(r, 12)))
        } else {
            let records = records::<24>(l, funnysize)?;
            let count = records.len() as c_int;
            nodes(l, records, |r| ([4, 6].map(|at| child(ushort(r, at), count)), extent(r, 8)))
        }
    })
}

/// A child in 16 bits. Broken files made by arguire qbsp have more than 32768 nodes, so any number of an existing node
/// is one, and only others are negative.
#[inline(always)]
fn child(n: c_int, count: c_int) -> c_int {
    if n >= count { n - 65536 } else { n }
}

unsafe fn nodes<const N: usize>(l: &Loader, records: &[[u8; N]], read: impl Fn(&[u8; N]) -> ([c_int; 2], Extent)) -> Result {
    let brush = &raw mut (*l.model).brush;
    if records.is_empty() {
        return map_error(c"Mod_Q1BSP_LoadNodes: missing BSP tree in %s");
    }
    if (*brush).num_leafs <= 0 {
        return map_error(c"Mod_Q1BSP_LoadNodes: no leafs in %s");
    }
    (*brush).data_nodes = l.alloc::<mnode_s>(records.len());
    (*brush).num_nodes = records.len() as c_int;
    let (num_planes, num_surfaces) = ((*brush).num_planes, (*l.model).num_surfaces);
    let (num_nodes, num_leafs) = ((*brush).num_nodes, (*brush).num_leafs);
    for (i, r) in records.iter().enumerate() {
        let out = (*brush).data_nodes.add(i);
        let n = int(r, 0);
        if n as u32 >= num_planes as u32 {
            return number_error(c"Mod_Q1BSP_LoadNodes: invalid plane index %i (file has only %i planes)", [n, num_planes]);
        }
        (*out).plane = (*brush).data_planes.add(n as usize);
        let (children, e) = read(r);
        ((*out).mins, (*out).maxs) = (e.mins, e.maxs);
        // (unsigned in the engine)
        if e.count != 0 && (e.count < 0 || !in_range(e.first, e.count, num_surfaces)) {
            let format = c"Mod_Q1BSP_LoadNodes: invalid surface index range %i+%i (file has only %i surfaces)";
            return number_error(format, [e.first, e.count, num_surfaces]);
        }
        ((*out).firstsurface, (*out).numsurfaces) = (e.first as u32, e.count as u32);
        (*out).children = children.map(|n| {
            node_or_leaf(l, n, |node, n| {
                if node {
                    (l.printf)(c"Mod_Q1BSP_LoadNodes: invalid node index %i (file has only %i nodes)\n".as_ptr(), n, num_nodes);
                } else {
                    (l.printf)(c"Mod_Q1BSP_LoadNodes: invalid leaf index %i (file has only %i leafs)\n".as_ptr(), n, num_leafs);
                }
            })
        });
    }
    check_nodes(l, core::iter::empty())?;
    set_parents(l, (*brush).data_nodes, |_| ())
}

/// Mod_Q1BSP_CheckWaterAlphaSupport: can a leaf with water or slime see an empty one? Then the map was made for
/// transparent water. The C looks at all leafs for each one in water; this compares its row of the table with the
/// clusters of all empty leafs.
///
/// # Safety
/// `loader` valid, xrs_q1bsp_leafs was called.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_wateralpha(loader: *const Loader) -> bool {
    let brush = &raw const (*(*loader).model).brush;
    // without vis data everything is visible
    if (*brush).data_pvsclusters.is_null() {
        return true;
    }
    let leafs = slice((*brush).data_leafs, (*brush).num_leafs);
    let rowsize = (*brush).num_pvsclusterbytes as usize;
    let table = slice((*brush).data_pvsclusters, (*brush).num_pvsclusters * (*brush).num_pvsclusterbytes);
    let mut empty = vec![0u8; rowsize];
    for leaf in leafs.iter().filter(|leaf| leaf.contents == CONTENTS_EMPTY && leaf.clusterindex >= 0) {
        empty[leaf.clusterindex as usize >> 3] |= 1 << (leaf.clusterindex & 7);
    }
    leafs
        .iter()
        .filter(|leaf| (leaf.contents == CONTENTS_WATER || leaf.contents == CONTENTS_SLIME) && leaf.clusterindex >= 0)
        .any(|leaf| table[leaf.clusterindex as usize * rowsize..][..rowsize].iter().zip(&empty).any(|(a, b)| a & b != 0))
}

/// the boxes the clipping hulls after the first (a point) are made for
const HULLS_Q1: [[[f32; 3]; 2]; 2] = [[[-16.0, -16.0, -24.0], [16.0, 16.0, 32.0]], [[-32.0, -32.0, -24.0], [32.0, 32.0, 64.0]]];
const HULLS_HL: [[[f32; 3]; 2]; 3] =
    [[[-16.0, -16.0, -36.0], [16.0, 16.0, 36.0]], [[-32.0, -32.0, -32.0], [32.0, 32.0, 32.0]], [[-16.0, -16.0, -18.0], [16.0, 16.0, 18.0]]];

/// Mod_Q1BSP_LoadClipnodes. The submodels check that they are trees.
///
/// The hulls that don't exist in the format get size 0; the C leaves whatever is on its stack there. Nothing uses them.
///
/// # Safety
/// `loader` valid, for the lump; the planes are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_clipnodes(loader: *const Loader) {
    (*loader).run(|l| {
        let funnysize = c"Mod_Q1BSP_LoadClipnodes: funny lump size in %s";
        if (*l.model).brush.isbsp2 {
            let records = records::<12>(l, funnysize)?;
            clipnodes(l, records, |r| [int(r, 4), int(r, 8)])
        } else {
            // numbers of nodes that don't exist are contents, see child
            let records = records::<8>(l, funnysize)?;
            let count = records.len() as c_int;
            clipnodes(l, records, |r| [4, 6].map(|at| child(ushort(r, at), count)))
        }
    })
}

unsafe fn clipnodes<const N: usize>(l: &Loader, records: &[[u8; N]], read: impl Fn(&[u8; N]) -> [c_int; 2]) -> Result {
    let (brush, q1) = (&raw const (*l.model).brush, &raw mut (*l.model).brushq1);
    let count = records.len() as c_int;
    (*q1).clipnodes = l.alloc::<mclipnode_s>(records.len());
    (*q1).numclipnodes = count;
    let sizes: &[[[f32; 3]; 2]] = if (*brush).ishlbsp { &HULLS_HL } else { &HULLS_Q1 };
    let hulls = &mut (*q1).hulls;
    for (i, hull) in hulls.iter_mut().enumerate().skip(1) {
        let [mins, maxs] = sizes.get(i - 1).copied().unwrap_or_default();
        *hull = hull_s {
            clipnodes: (*q1).clipnodes,
            planes: (*brush).data_planes,
            firstclipnode: 0,
            lastclipnode: count - 1,
            clip_mins: mins,
            clip_maxs: maxs,
            clip_size: core::array::from_fn(|k| maxs[k] - mins[k]),
        };
    }
    for (out, r) in slice_mut((*q1).clipnodes, count).iter_mut().zip(records) {
        out.planenum = int(r, 0);
        if out.planenum as u32 >= (*brush).num_planes as u32 {
            return map_error(c"%s: Corrupt clipping hull(out of range planenum)");
        }
        out.children = read(r);
        if out.children[0].max(out.children[1]) >= count {
            return map_error(c"%s: Corrupt clipping hull (invalid child index)");
        }
    }
    Ok(())
}

/// Checks that the clipnodes under the `roots` are trees. All of these are below the number of clipnodes.
pub(super) unsafe fn check_clipnodes(l: &Loader, roots: impl Iterator<Item = usize>) -> Result {
    let q1 = &raw const (*l.model).brushq1;
    let nodes = slice((*q1).clipnodes, (*q1).numclipnodes);
    check(nodes.len(), roots, |i, side| usize::try_from(nodes[i].children[side]).ok())
}

/// Mod_Q1BSP_MakeHull0: the drawing nodes again, as clipping hull for points
///
/// Contents in the map that aren't negative (none are, in a valid one) become empty, which they count as. In the C
/// they turn into the number of a node, and traces end up there.
///
/// # Safety
/// `loader` valid, the nodes are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q1bsp_makehull0(loader: *const Loader) {
    (*loader).run(|l| {
        let brush = &raw const (*l.model).brush;
        let nodes = (*brush).data_nodes;
        let out = l.alloc::<mclipnode_s>((*brush).num_nodes as usize);
        let hull = &raw mut (*l.model).brushq1.hulls[0];
        (*hull).clipnodes = out;
        (*hull).firstclipnode = 0;
        (*hull).lastclipnode = (*brush).num_nodes - 1;
        (*hull).planes = (*brush).data_planes;
        for i in 0..(*brush).num_nodes as usize {
            let node = nodes.add(i);
            *out.add(i) = mclipnode_s {
                planenum: (*node).plane.offset_from((*brush).data_planes) as c_int,
                children: (*node).children.map(|c| {
                    if !(*c).plane.is_null() {
                        c.offset_from(nodes) as c_int
                    } else {
                        let contents = (*(c as *const mleaf_s)).contents;
                        if contents < 0 { contents } else { CONTENTS_EMPTY }
                    }
                }),
            };
        }
        Ok(())
    })
}
