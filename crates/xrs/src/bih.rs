// Copyright (C) 2010-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc) and Rudolf Polzer (divVerent)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/bih.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Bounding interval hierarchy (replaces engine/bih.c): built for every collision and render mesh at load, walked
//! by decal placement. Same tree, node for node and byte for byte, as the C version.

use std::os::raw::c_int;

pub const BIH_MAXUNORDEREDCHILDREN: usize = 8;
pub const BIHERROR_OUT_OF_NODES: c_int = 1;
pub const BIH_SPLITX: c_int = 0;
pub const BIH_UNORDERED: c_int = 3;
pub const BIH_RENDERTRIANGLE: c_int = 6;

/// `bih_node_t`. The C struct has a union of {front, back, frontmin, backmax} with `children[8]`; it is kept as
/// raw 32-bit words so every byte matches.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BihNode {
    pub kind: c_int,
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub u: [i32; BIH_MAXUNORDEREDCHILDREN],
}

impl BihNode {
    #[inline]
    fn front(&self) -> i32 {
        self.u[0]
    }
    #[inline]
    fn back(&self) -> i32 {
        self.u[1]
    }
    #[inline]
    fn frontmin(&self) -> f32 {
        f32::from_bits(self.u[2] as u32)
    }
    #[inline]
    fn backmax(&self) -> f32 {
        f32::from_bits(self.u[3] as u32)
    }
}

/// `bih_leaf_t`
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BihLeaf {
    pub kind: c_int,
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub textureindex: c_int,
    pub surfaceindex: c_int,
    pub itemindex: c_int,
}

/// `bih_t`
#[repr(C)]
pub struct Bih {
    pub numleafs: c_int,
    pub leafs: *mut BihLeaf,
    pub numnodes: c_int,
    pub nodes: *mut BihNode,
    pub rootnode: c_int,
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub maxnodes: c_int,
    pub error: c_int,
    pub leafsort: *mut c_int,
    pub leafsortscratch: *mut c_int,
}

const _: () = assert!(std::mem::size_of::<BihNode>() == 60);
const _: () = assert!(std::mem::size_of::<BihLeaf>() == 40);
const _: () = assert!(std::mem::size_of::<Bih>() == 88);

/// The builder over safe slices; `numnodes`/`error` mirror the C fields.
struct Builder<'a> {
    leafs: &'a [BihLeaf],
    nodes: &'a mut [BihNode],
    numnodes: usize,
    error: c_int,
    scratch: &'a mut [c_int],
}

impl Builder<'_> {
    /// `BIH_BuildNode`: returns the node number, writes the children's bounds to `total`.
    fn build_node(&mut self, leaflist: &mut [c_int], total: &mut ([f32; 3], [f32; 3])) -> c_int {
        let first = &self.leafs[leaflist[0] as usize];
        let (mut mins, mut maxs) = (first.mins, first.maxs);
        for &l in &leaflist[1..] {
            let c = &self.leafs[l as usize];
            for k in 0..3 {
                if mins[k] > c.mins[k] {
                    mins[k] = c.mins[k];
                }
                if maxs[k] < c.maxs[k] {
                    maxs[k] = c.maxs[k];
                }
            }
        }
        let size = [maxs[0] - mins[0], maxs[1] - mins[1], maxs[2] - mins[2]];
        *total = (mins, maxs);
        // out of nodes is the caller's fault, but don't crash
        if self.numnodes == self.nodes.len() {
            if self.error == 0 {
                self.error = BIHERROR_OUT_OF_NODES;
            }
            return 0;
        }
        let nodenum = self.numnodes;
        self.numnodes += 1;
        // front, back, frontmin, backmax = 0, then children[] = -1 over the same words (as the C does)
        let mut node = BihNode { kind: 0, mins, maxs, u: [-1; BIH_MAXUNORDEREDCHILDREN] };
        let n = leaflist.len();
        if n <= BIH_MAXUNORDEREDCHILDREN {
            node.kind = BIH_UNORDERED;
            node.u[..n].copy_from_slice(leaflist);
            self.nodes[nodenum] = node;
            return nodenum as c_int;
        }
        let mut longestaxis = 0;
        if size[0] < size[1] {
            longestaxis = 1;
        }
        if size[longestaxis] < size[2] {
            longestaxis = 2;
        }
        // try each axis from the longest; when all fail every child has the same bounds: split the list in half
        let (mut axis, mut front, mut back) = (0usize, 0usize, 0usize);
        let _ = back;
        let mut j = 0;
        while j < 3 {
            axis = (longestaxis + j) % 3;
            let splitdist = (mins[axis] + maxs[axis]) * 0.5f32;
            front = 0;
            back = 0;
            for i in 0..n {
                let l = leaflist[i];
                let c = &self.leafs[l as usize];
                let d = (c.mins[axis] + c.maxs[axis]) * 0.5f32;
                if d < splitdist {
                    self.scratch[back] = l;
                    back += 1;
                } else {
                    leaflist[front] = l;
                    front += 1;
                }
            }
            leaflist[front..front + back].copy_from_slice(&self.scratch[..back]);
            if front != 0 && back != 0 {
                break;
            }
            j += 1;
        }
        if j == 3 {
            axis = 0;
            back = n >> 1;
            front = n - back;
        }
        node.kind = BIH_SPLITX + axis as c_int;
        // the node is stored before its children are built (they may run out of nodes and read nothing of it)
        self.nodes[nodenum] = node;
        let (left, right) = leaflist.split_at_mut(front);
        let mut fb = ([0f32; 3], [0f32; 3]);
        let f = self.build_node(left, &mut fb);
        self.nodes[nodenum].u[0] = f;
        self.nodes[nodenum].u[2] = fb.0[axis].to_bits() as i32;
        let mut bb = ([0f32; 3], [0f32; 3]);
        let b = self.build_node(right, &mut bb);
        self.nodes[nodenum].u[1] = b;
        self.nodes[nodenum].u[3] = bb.1[axis].to_bits() as i32;
        nodenum as c_int
    }
}

/// `int BIH_Build(bih_t *bih, int numleafs, bih_leaf_t *leafs, int maxnodes, bih_node_t *nodes, int *temp_leafsort,
/// int *temp_leafsortscratch)`
///
/// # Safety
/// As the C function: `leafs` has `numleafs` entries, `nodes` `maxnodes`, both temp arrays `numleafs` ints, and
/// `numleafs` > 0 (the C reads leaf 0 regardless).
#[no_mangle]
pub unsafe extern "C" fn BIH_Build(
    bih: *mut Bih,
    numleafs: c_int,
    leafs: *mut BihLeaf,
    maxnodes: c_int,
    nodes: *mut BihNode,
    temp_leafsort: *mut c_int,
    temp_leafsortscratch: *mut c_int,
) -> c_int {
    let nl = numleafs.max(0) as usize;
    let nn = maxnodes.max(0) as usize;
    let leafslice = std::slice::from_raw_parts(leafs, nl);
    let nodeslice = std::slice::from_raw_parts_mut(nodes, nn);
    let sort = std::slice::from_raw_parts_mut(temp_leafsort, nl);
    let scratch = std::slice::from_raw_parts_mut(temp_leafsortscratch, nl);
    // clear what gets rebuilt (zero bytes, as the memset)
    for n in nodeslice.iter_mut() {
        *n = BihNode { kind: 0, mins: [0.0; 3], maxs: [0.0; 3], u: [0; BIH_MAXUNORDEREDCHILDREN] };
    }
    for (i, s) in sort.iter_mut().enumerate() {
        *s = i as c_int;
    }
    let mut b = Builder { leafs: leafslice, nodes: nodeslice, numnodes: 0, error: 0, scratch };
    let mut total = ([0f32; 3], [0f32; 3]);
    let root = if nl > 0 { b.build_node(sort, &mut total) } else { 0 };
    std::ptr::write(
        bih,
        Bih {
            numleafs,
            leafs,
            numnodes: b.numnodes as c_int,
            nodes,
            rootnode: root,
            mins: total.0,
            maxs: total.1,
            maxnodes,
            error: b.error,
            leafsort: temp_leafsort,
            leafsortscratch: temp_leafsortscratch,
        },
    );
    b.error
}

fn triangles_for_box(
    bih: &Bih,
    mut nodenum: c_int,
    out_idx: &mut [c_int],
    mut out_surf: Option<&mut [c_int]>,
    count: &mut c_int,
    mins: &[f32; 3],
    maxs: &[f32; 3],
) {
    loop {
        // SAFETY: node numbers come from the builder and are < numnodes
        let node = unsafe { &*bih.nodes.add(nodenum as usize) };
        if node.kind == BIH_UNORDERED {
            for &child in node.u.iter() {
                if child < 0 {
                    break;
                }
                // SAFETY: leaf indexes stored by the builder are < numleafs
                let leaf = unsafe { &*bih.leafs.add(child as usize) };
                if mins[0] > leaf.maxs[0] || maxs[0] < leaf.mins[0] || mins[1] > leaf.maxs[1] || maxs[1] < leaf.mins[1] || mins[2] > leaf.maxs[2] || maxs[2] < leaf.mins[2] {
                    continue;
                }
                if leaf.kind == BIH_RENDERTRIANGLE {
                    let k = *count as usize;
                    if k >= out_idx.len() {
                        *count += 1; // so the caller can detect overflow
                        continue;
                    }
                    if let Some(s) = out_surf.as_deref_mut() {
                        s[k] = leaf.surfaceindex;
                    }
                    out_idx[k] = leaf.itemindex;
                    *count += 1;
                }
            }
            return;
        }
        let axis = (node.kind - BIH_SPLITX) as usize;
        if mins[axis] < node.backmax() {
            if maxs[axis] > node.frontmin() {
                triangles_for_box(bih, node.front(), out_idx, out_surf.as_deref_mut(), count, mins, maxs);
            }
            nodenum = node.back();
            continue;
        }
        if maxs[axis] > node.frontmin() {
            nodenum = node.front();
            continue;
        }
        return;
    }
}

/// `int BIH_GetTriangleListForBox(const bih_t *bih, int maxtriangles, int *trianglelist_idx, int *trianglelist_surf,
/// const float *mins, const float *maxs)`
///
/// # Safety
/// As the C function: a built `bih`, `trianglelist_idx` (and `trianglelist_surf` unless NULL) of `maxtriangles`.
#[no_mangle]
pub unsafe extern "C" fn BIH_GetTriangleListForBox(
    bih: *const Bih,
    maxtriangles: c_int,
    trianglelist_idx: *mut c_int,
    trianglelist_surf: *mut c_int,
    mins: *const f32,
    maxs: *const f32,
) -> c_int {
    let bih = &*bih;
    let m = maxtriangles.max(0) as usize;
    let idx = std::slice::from_raw_parts_mut(trianglelist_idx, m);
    let surf = if trianglelist_surf.is_null() { None } else { Some(std::slice::from_raw_parts_mut(trianglelist_surf, m)) };
    let mins = &*(mins as *const [f32; 3]);
    let maxs = &*(maxs as *const [f32; 3]);
    let mut count = 0;
    if bih.numnodes > 0 {
        triangles_for_box(bih, bih.rootnode, idx, surf, &mut count, mins, maxs);
    }
    count
}
