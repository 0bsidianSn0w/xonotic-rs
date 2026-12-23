// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c and engine/polygon.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Portals: the polygons through which one leaf of the BSP tree touches the next (Mod_BSP_MakePortals), for all kinds
//! of BSP maps, if mod_bsp_portalize is on. Each node adds a polygon on its plane, as large as the space the node
//! covers, and cuts the ones it was given from above in two, one part for each child.
//!
//! The C keeps portals of 1.6 kB in an array it searches for a free place, in singly linked lists it goes through to
//! remove one. Here the points are apart, in one list for all, and the lists are doubly linked. Order matters: the
//! lists, the numbers of the portals and the points in each are the same as in the C.

use super::faces::{c_max, c_min, extend};
use super::geometry::plane;
use super::lump::*;
use super::tree::{runaway, visit_limit, walk};
use crate::brushbuild::{divide_front, quad_for_plane};
use crate::sys::{mleaf_s, mnode_s, mportal_s, mvertex_s};
use core::ptr::null_mut;

/// MAX_PORTALPOINTS
const MAX_POINTS: usize = 64;
/// PORTAL_DIST_EPSILON
const EPSILON: f64 = 1.0 / 32.0;
type Points = [f64; 3 * MAX_POINTS];

const NONE: u32 = u32::MAX;

struct Portal {
    /// normal and distance
    plane: [f32; 4],
    /// in front of the plane and behind it; they can be the same leaf, as leaf 0 can be shared by all solid space
    nodes: [*mut mnode_s; 2],
    /// where the points are in `Portals::points`, how many, and for how many there is room
    start: usize,
    count: usize,
    room: usize,
}

/// All portals, and for each node and leaf a list of those that touch it. The lists consist of links, two for each
/// portal: portal number * 2 + side. While the portals are made, the `portals` of nodes and leafs isn't a pointer but
/// the first link + 1.
struct Portals {
    portals: Vec<Portal>,
    next: Vec<u32>,
    previous: Vec<u32>,
    points: Vec<f64>,
}

impl Portals {
    unsafe fn head(node: *mut mnode_s) -> u32 {
        ((*node).portals as usize).wrapping_sub(1) as u32
    }

    unsafe fn set_head(node: *mut mnode_s, link: u32) {
        (*node).portals = if link == NONE { null_mut() } else { core::ptr::without_provenance_mut(link as usize + 1) };
    }

    /// a new portal, in no list yet
    fn add(&mut self, plane: [f32; 4], points: &[f64]) -> usize {
        let start = self.points.len();
        self.points.extend_from_slice(points);
        let count = points.len() / 3;
        self.portals.push(Portal { plane, nodes: [null_mut(); 2], start, count, room: count });
        self.next.extend([NONE; 2]);
        self.previous.extend([NONE; 2]);
        self.portals.len() - 1
    }

    fn points(&self, portal: usize) -> &[f64] {
        let p = &self.portals[portal];
        &self.points[p.start..][..p.count * 3]
    }

    fn set_points(&mut self, portal: usize, points: &[f64]) {
        let p = &mut self.portals[portal];
        p.count = points.len() / 3;
        if p.count > p.room {
            p.start = self.points.len();
            p.room = p.count;
            self.points.extend_from_slice(points);
        } else {
            self.points[p.start..][..points.len()].copy_from_slice(points);
        }
    }

    /// AddPortalToNodes. In the list of a leaf that is on both sides it is only once, as the C never follows the
    /// other link either.
    unsafe fn link(&mut self, portal: usize, nodes: [*mut mnode_s; 2]) {
        self.portals[portal].nodes = nodes;
        let sides = if nodes[0] == nodes[1] { 1 } else { 2 };
        for (side, &node) in nodes.iter().enumerate().take(sides) {
            let link = (portal * 2 + side) as u32;
            let head = Self::head(node);
            self.next[link as usize] = head;
            self.previous[link as usize] = NONE;
            if head != NONE {
                self.previous[head as usize] = link;
            }
            Self::set_head(node, link);
        }
    }

    /// RemovePortalFromNodes, for a portal between two different nodes
    unsafe fn unlink(&mut self, portal: usize) {
        for side in 0..2 {
            let link = portal * 2 + side;
            let (next, previous) = (self.next[link], self.previous[link]);
            if next != NONE {
                self.previous[next as usize] = previous;
            }
            if previous != NONE {
                self.next[previous as usize] = next;
            } else {
                Self::set_head(self.portals[portal].nodes[side], next);
            }
        }
    }
}

/// `PolygonD_Divide`: the parts of a polygon in front of a plane and behind it, with how many points they have. That
/// can be more than MAX_POINTS, but only so many are written.
fn divide(points: &[f64], plane: [f32; 4], front: &mut Points, back: &mut Points) -> [usize; 2] {
    let [nx, ny, nz, dist] = plane.map(|v| v as f64);
    let distance = |p: &[f64; 3]| p[0] * nx + p[1] * ny + p[2] * nz - dist;
    fn put(out: &mut Points, count: &mut usize, p: [f64; 3]) {
        if *count < MAX_POINTS {
            out[*count * 3..][..3].copy_from_slice(&p);
        }
        *count += 1;
    }
    let mut counts = [0; 2];
    let points = points.as_chunks::<3>().0;
    let Some(first) = points.first() else { return counts };
    let mut ndist = distance(first);
    for (i, p) in points.iter().enumerate() {
        let pdist = ndist;
        let n = points.get(i + 1).unwrap_or(first);
        ndist = distance(n);
        if pdist >= -EPSILON {
            put(front, &mut counts[0], *p);
        }
        if pdist <= EPSILON {
            put(back, &mut counts[1], *p);
        }
        if (pdist > EPSILON && ndist < -EPSILON) || (pdist < -EPSILON && ndist > EPSILON) {
            let frac = pdist / (pdist - ndist);
            let cut = [p[0] + frac * (n[0] - p[0]), p[1] + frac * (n[1] - p[1]), p[2] + frac * (n[2] - p[2])];
            put(front, &mut counts[0], cut);
            put(back, &mut counts[1], cut);
        }
    }
    counts
}

/// Mod_BSP_RecursiveNodePortals for one node, without the recursion
unsafe fn node_portals(l: &Loader, all: &mut Portals, node: *mut mnode_s) -> Result {
    let nodeplane = (*(*node).plane).__bindgen_anon_1.normal_and_dist;
    let [front, back] = (*node).children;
    if front == back {
        return number_error(c"Mod_BSP_RecursiveNodePortals: corrupt node hierarchy", []);
    }

    // create the new portal by generating a polygon for the node plane, and clipping it by all of the other portals
    // (which came from nodes above this one)
    let mut buffers = [[0.0; 3 * MAX_POINTS]; 2];
    let [n0, n1, n2, d] = nodeplane.map(|v| v as f64);
    quad_for_plane(&mut buffers[0], n0, n1, n2, d, 1024.0 * 1024.0 * 1024.0);
    let mut current = 0;
    let mut count = 4;
    let mut link = Portals::head(node);
    while link != NONE {
        let p = &all.portals[link as usize / 2];
        if p.nodes[0] == p.nodes[1] {
            return number_error(c"Mod_BSP_RecursiveNodePortals: portal has same node on both sides(1)", []);
        }
        let clip = if link & 1 == 0 { p.plane } else { p.plane.map(|v| -v) }.map(|v| v as f64);
        let [a, b] = &mut buffers;
        let (from, to) = if current == 0 { (a, b) } else { (b, a) };
        count = divide_front(from, count, clip[0], clip[1], clip[2], clip[3], EPSILON, MAX_POINTS, to);
        current ^= 1;
        if count == 0 || count >= MAX_POINTS {
            break;
        }
        link = all.next[link as usize];
    }
    if count < 3 {
        (l.printf)(c"%s".as_ptr(), c"^3Mod_BSP_RecursiveNodePortals: WARNING: new portal was clipped away\n".as_ptr());
        count = 0;
    } else if count >= MAX_POINTS {
        (l.printf)(c"%s".as_ptr(), c"^3Mod_BSP_RecursiveNodePortals: WARNING: new portal has too many points\n".as_ptr());
        count = 0;
    }
    let portal = all.add(nodeplane, &buffers[current][..count * 3]);
    all.link(portal, [front, back]);

    // split the portals of this node along this node's plane and assign them to the children of this node (migrating
    // the portals downward through the tree)
    let mut link = Portals::head(node);
    while link != NONE {
        let (portal, side) = (link as usize / 2, link as usize & 1);
        link = all.next[link as usize];
        let nodes = all.portals[portal].nodes;
        if nodes[0] == nodes[1] {
            return number_error(c"Mod_BSP_RecursiveNodePortals: portal has same node on both sides(2)", []);
        }
        if all.portals[portal].count == 0 {
            continue;
        }
        all.unlink(portal);
        let other = nodes[side ^ 1];
        let between = |child| if side == 0 { [child, other] } else { [other, child] };

        // cut the portal into two portals, one on each side of the node plane
        let [a, b] = &mut buffers;
        let [numfront, numback] = divide(all.points(portal), nodeplane, a, b);
        if numfront == 0 {
            all.link(portal, between(back));
        } else if numback == 0 {
            all.link(portal, between(front));
        } else {
            // the portal is split (the C writes past the end of a part with more than MAX_PORTALPOINTS points)
            let split = all.add(all.portals[portal].plane, &b[..numback.min(MAX_POINTS) * 3]);
            all.set_points(portal, &a[..numfront.min(MAX_POINTS) * 3]);
            all.link(portal, between(front));
            all.link(split, between(back));
        }
    }
    // what is left are portals without points, which nothing looks at again (the C leaves a pointer to freed memory)
    (*node).portals = null_mut();
    Ok(())
}

/// the cluster of a leaf
unsafe fn cluster(leaf: *mut mnode_s) -> i32 {
    (*(leaf as *mut mleaf_s)).clusterindex
}

/// Mod_BSP_FinalizePortals: stores the portals in the model, each once for both directions, and makes the boxes of the
/// leafs and nodes fit them (because qbsp is very sloppy).
unsafe fn finalize(l: &Loader, all: &Portals, root: *mut mnode_s) -> Result {
    let brush = &raw mut (*l.model).brush;
    let leafs = slice_mut((*brush).data_leafs, (*brush).num_leafs);
    let recalculate = l.recalculatenodeboxes != 0;
    for leaf in leafs {
        leaf.portals = null_mut();
        if recalculate {
            leaf.mins = [2000000000.0; 3];
            leaf.maxs = [-2000000000.0; 3];
        }
    }
    // leaf 0 is the shared solid leaf, it can have many portals inside with leaf 0 on both sides
    let real = |p: &&Portal| p.count >= 3 && p.nodes[0] != p.nodes[1];
    let open = |p: &Portal| cluster(p.nodes[0]) >= 0 && cluster(p.nodes[1]) >= 0;
    let (mut numportals, mut numpoints) = (0, 0);
    for p in all.portals.iter().filter(real).filter(|p| open(p)) {
        numportals += 2;
        numpoints += p.count * 2;
    }
    if numpoints > i32::MAX as usize {
        return runaway();
    }
    // one block for both
    let data: *mut u8 = l.alloc(numportals * size_of::<mportal_s>() + numpoints * size_of::<mvertex_s>());
    (*brush).data_portals = data as *mut mportal_s;
    (*brush).num_portals = numportals as i32;
    (*brush).data_portalpoints = data.wrapping_add(numportals * size_of::<mportal_s>()) as *mut mvertex_s;
    (*brush).num_portalpoints = numpoints as i32;

    let mut portal = (*brush).data_portals;
    let mut point = (*brush).data_portalpoints;
    for p in all.portals.iter().filter(real) {
        let points = all.points[p.start..][..p.count * 3].as_chunks::<3>().0;
        if open(p) {
            // first back to front (forward portal), then front to back
            for backward in [false, true] {
                let out = &mut *portal;
                out.points = point;
                out.numpoints = p.count as i32;
                out.plane = plane(if backward { p.plane.map(|v| -v) } else { p.plane });
                let leaf = |side: usize| p.nodes[side] as *mut mleaf_s;
                (out.here, out.past) = if backward { (leaf(0), leaf(1)) } else { (leaf(1), leaf(0)) };
                for j in 0..p.count {
                    let from = if backward { p.count - 1 - j } else { j };
                    (*point.add(j)).position = points[from].map(|v| v as f32);
                }
                let first = (*point).position;
                (out.mins, out.maxs) = (first, first);
                for j in 1..p.count {
                    extend(&mut out.mins, &mut out.maxs, &(*point.add(j)).position);
                }
                point = point.add(p.count);
                // link into leaf's portal chain
                out.next = (*out.here).portals;
                (*out.here).portals = portal;
                portal = portal.add(1);
            }
        }
        // add the portal's polygon points to the leaf bounding boxes
        if recalculate {
            for node in p.nodes {
                let leaf = &mut *(node as *mut mleaf_s);
                for v in points {
                    for k in 0..3 {
                        // compared as doubles, stored as floats
                        if leaf.mins[k] as f64 > v[k] {
                            leaf.mins[k] = v[k] as f32;
                        }
                        if (leaf.maxs[k] as f64) < v[k] {
                            leaf.maxs[k] = v[k] as f32;
                        }
                    }
                }
            }
        }
    }

    // now recalculate the node bounding boxes from the leafs (Mod_BSP_RecursiveRecalcNodeBBox)
    if recalculate {
        let mut order = Vec::new();
        walk(root, visit_limit((*brush).num_nodes), |node, _| {
            if !(*node).plane.is_null() {
                order.push(node);
            }
        })?;
        for &node in order.iter().rev() {
            let [a, b] = (*node).children;
            for k in 0..3 {
                (*node).mins[k] = c_min((*a).mins[k], (*b).mins[k]);
                (*node).maxs[k] = c_max((*a).maxs[k], (*b).maxs[k]);
            }
        }
    }
    Ok(())
}

/// Mod_BSP_MakePortals
///
/// # Safety
/// `loader` valid (only the model and settings are used, not the file), and the nodes, leafs and planes of its model
/// are loaded, with no portals.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_makeportals(loader: *const Loader) {
    (*loader).run(|l| {
        let brush = &raw const (*l.model).brush;
        let root = (*brush).data_nodes.offset((*l.model).brushq1.hulls[0].firstclipnode as isize);
        let mut all = Portals { portals: Vec::new(), next: Vec::new(), previous: Vec::new(), points: Vec::new() };
        // the order of the C's recursion: front child first
        let mut waiting = vec![root];
        let mut visits = 0;
        let mut result = Ok(());
        while let Some(node) = waiting.pop() {
            if (*node).plane.is_null() {
                continue;
            }
            visits += 1;
            if visits > visit_limit((*brush).num_nodes) || all.portals.len() > i32::MAX as usize {
                result = runaway();
                break;
            }
            result = node_portals(l, &mut all, node);
            if result.is_err() {
                break;
            }
            waiting.extend([(*node).children[1], (*node).children[0]]);
        }
        if result.is_err() {
            // leave no links behind that look like pointers
            slice_mut((*brush).data_nodes, (*brush).num_nodes).iter_mut().for_each(|n| n.portals = null_mut());
            slice_mut((*brush).data_leafs, (*brush).num_leafs).iter_mut().for_each(|n| n.portals = null_mut());
            return result;
        }
        finalize(l, &all, root)
    })
}
