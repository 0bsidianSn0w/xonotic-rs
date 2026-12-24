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

//! Walks over BSP trees, and the check that they are trees.

use crate::q3load::lump::{Loader, Result};
use crate::q3load::tree::{leaf_contents, runaway, visit_limit, walk};
use crate::sys::{mleaf_s, mnode_s};
use core::ffi::c_int;

/// How many nodes may be above each other. Code that uses the trees recurses this deep. The largest maps have a
/// few hundred.
const MAX_DEPTH: u32 = 8192;
/// How many nodes there may be, counting those with several parents for each: compilers merge equal parts of clipping
/// hulls, but with a small file that is nothing but such nodes, a trace would never end.
const MAX_VISITS: u64 = 1 << 28;

/// Checks that no node is its own ancestor, and the limits above. `child` gives child 0 or 1 of a node, None if it is
/// a leaf. The nodes and roots are below `count`.
pub fn check(count: usize, roots: impl Iterator<Item = usize>, child: impl Fn(usize, usize) -> Option<usize>) -> Result {
    // height of the tree and number of nodes under each node
    const NEW: (u32, u64) = (0, 0);
    const OPEN: (u32, u64) = (u32::MAX, 0);
    let join = |sizes: &[(u32, u64)], i: usize| {
        let [a, b] = [0, 1].map(|side| child(i, side).map_or(NEW, |c| sizes[c]));
        (a.0.max(b.0) + 1, a.1.saturating_add(b.1).saturating_add(1))
    };
    let fits = |(height, visits): (u32, u64)| height <= MAX_DEPTH && visits <= MAX_VISITS;

    let mut sizes = vec![NEW; count];
    // compilers write nodes before their children, so one pass from the end is enough
    let mut simple = true;
    for i in (0..count).rev() {
        if [0, 1].iter().any(|&side| child(i, side).is_some_and(|c| c <= i)) {
            simple = false;
            break;
        }
        sizes[i] = join(&sizes, i);
        if !fits(sizes[i]) {
            simple = false;
            break;
        }
    }
    if simple {
        return Ok(());
    }

    // any order: a node is done when both children are
    sizes.fill(NEW);
    let mut path: Vec<usize> = Vec::new();
    for root in roots {
        path.push(root);
        while let Some(&i) = path.last() {
            if sizes[i] != NEW && sizes[i] != OPEN {
                path.pop();
                continue;
            }
            let children = [0, 1].map(|side| child(i, side));
            if sizes[i] == NEW {
                sizes[i] = OPEN;
                for c in children.into_iter().flatten() {
                    match sizes[c] {
                        OPEN => return runaway(),
                        NEW => path.push(c),
                        _ => {}
                    }
                }
            } else {
                // (a child that is still open here is an ancestor)
                if children.into_iter().flatten().any(|c| sizes[c] == OPEN) {
                    return runaway();
                }
                sizes[i] = join(&sizes, i);
                if !fits(sizes[i]) {
                    return runaway();
                }
                path.pop();
            }
        }
    }
    Ok(())
}

/// `check` for the drawing nodes of the model, from node 0 and the `roots`
pub unsafe fn check_nodes(l: &Loader, roots: impl Iterator<Item = usize>) -> Result {
    let brush = &raw const (*l.model).brush;
    let nodes = (*brush).data_nodes;
    check((*brush).num_nodes as usize, core::iter::once(0).chain(roots), |i, side| {
        let c = (*nodes.add(i)).children[side];
        // leafs have no plane
        if (*c).plane.is_null() { None } else { Some(c.offset_from(nodes) as usize) }
    })
}

/// Mod_BSP_LoadNodes_RecursiveSetParent: the parents of the nodes and leafs under `root`, and the supercontents of
/// what is in them. `leaf` gets each leaf, too.
pub unsafe fn set_parents(l: &Loader, root: *mut mnode_s, mut leaf: impl FnMut(&mleaf_s)) -> Result {
    // the contents need the children done first, so the nodes wait for the way back
    let mut order = Vec::new();
    walk(root, visit_limit((*l.model).brush.num_nodes), |node, parent| {
        (*node).parent = parent;
        if (*node).plane.is_null() {
            let node = &mut *(node as *mut mleaf_s);
            leaf_contents(l, node);
            leaf(node);
        } else {
            order.push(node);
        }
    })?;
    for &node in order.iter().rev() {
        let [a, b] = (*node).children;
        (*node).combinedsupercontents = (*a).combinedsupercontents | (*b).combinedsupercontents;
    }
    Ok(())
}

/// The node or leaf with a number from the file: from -1 down, those are leafs. One that doesn't exist becomes the
/// solid leaf 0, and `invalid` is told.
#[inline(always)]
pub unsafe fn node_or_leaf(l: &Loader, n: c_int, invalid: impl FnOnce(bool, c_int)) -> *mut mnode_s {
    let brush = &raw const (*l.model).brush;
    if n >= 0 {
        if n < (*brush).num_nodes {
            return (*brush).data_nodes.add(n as usize);
        }
        invalid(true, n);
    } else {
        let n = -(n + 1);
        if n < (*brush).num_leafs {
            return (*brush).data_leafs.add(n as usize) as *mut mnode_s;
        }
        invalid(false, n);
    }
    (*brush).data_leafs as *mut mnode_s
}
