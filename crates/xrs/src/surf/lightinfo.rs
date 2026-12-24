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

//! `R_Mod_GetLightInfo`: which leafs, surfaces and triangles of the world a light reaches, and which triangles cast
//! shadows. Done once for a light that doesn't move, every frame for the others.

use super::cull::{Planes, NONE};
use super::env::{bit, set_bit, Env, SvbspNode};
use crate::material::env::{material as mf, max, min};
use crate::sys::*;
use crate::v4::V4;
use core::ffi::{c_int, c_uchar, c_uint};
use core::mem::{size_of, MaybeUninit};
use core::ptr::{null, null_mut};

type Vec3 = [f32; 3];

/// GETLIGHTINFO_MAXNODESTACK
const NODESTACK: usize = 4096;

/// A box as two vectors
#[derive(Clone, Copy)]
struct Box3 {
    mins: V4,
    maxs: V4,
}

impl Box3 {
    #[inline(always)]
    fn new(mins: &Vec3, maxs: &Vec3) -> Box3 {
        // SAFETY: three floats each
        unsafe { Box3 { mins: V4::load3(mins.as_ptr()), maxs: V4::load3(maxs.as_ptr()) } }
    }
    /// `BoxesOverlap`
    #[inline(always)]
    fn overlaps(&self, b: &Box3) -> bool {
        self.mins.le3(b.maxs) && b.mins.le3(self.maxs)
    }
    /// `BoxInsideBox`
    #[inline(always)]
    fn contains(&self, b: &Box3) -> bool {
        self.mins.le3(b.mins) && b.maxs.le3(self.maxs)
    }
    /// `TriangleBBoxOverlapsBox`
    #[inline(always)]
    fn overlaps_triangle(&self, t: &Triangle) -> bool {
        let [a, b, c] = t.v;
        a.min(b.min(c)).lt3(self.maxs) && self.mins.lt3(a.max(b.max(c)))
    }
}

struct Triangle {
    v: [V4; 3],
}

impl Triangle {
    /// triangle `t` of a mesh
    #[inline(always)]
    unsafe fn load(mesh: &surfmesh_t, t: c_int) -> Triangle {
        let e = mesh.data_element3i.offset(t as isize * 3);
        let vertex = |i: usize| V4::load3(mesh.data_vertex3f.offset(*e.add(i) as isize * 3));
        Triangle { v: [vertex(0), vertex(1), vertex(2)] }
    }
    fn points(&self) -> [Vec3; 3] {
        self.v.map(|v| v.xyz())
    }
    /// `PointInfrontOfTriangle`
    #[inline(always)]
    fn faces(&self, p: V4) -> bool {
        let [a, b, c] = self.v;
        // the triangle's normal, with the terms of TriangleNormal
        (p - a).dot((a - b).cross(c - b)) > 0.0
    }
}

/// the flags of the texture looked up last; many surfaces in a row have the same one
struct Flags {
    texture: *mut texture_t,
    flags: c_int,
}

impl Flags {
    const NONE: Flags = Flags { texture: null_mut(), flags: 0 };
    #[inline(always)]
    unsafe fn get(&mut self, env: &Env, texture: *mut texture_t) -> c_int {
        if self.texture != texture {
            *self = Flags { texture, flags: (*(env.currenttexture)(texture)).currentmaterialflags };
        }
        self.flags
    }
}

/// what the tree of occluders is used for
#[derive(Clone, Copy, PartialEq)]
enum Occluders {
    /// there is no tree
    None,
    /// it is being made
    Insert,
    /// what it hides is left out
    Test,
}

/// `r_q1bsp_getlightinfo_t`
struct Info<'a> {
    env: &'a Env,
    model: &'a model_t,
    origin: Vec3,
    lightmins: Vec3,
    lightmaxs: Vec3,
    light: Box3,
    frustum: Planes,
    /// the clusters the light may reach, null for all
    pvs: *const c_uchar,
    /// all triangles cast shadows
    noocclusion: bool,
    /// shadows are cast by surfaces facing the light (otherwise by the ones facing away)
    frontsidecasting: bool,
    occluders: Occluders,
    outleaflist: *mut c_int,
    outleafpvs: *mut c_uchar,
    outnumleafs: c_int,
    outsurfacelist: *mut c_int,
    outsurfacepvs: *mut c_uchar,
    outnumsurfaces: c_int,
    outshadowtrispvs: *mut c_uchar,
    outlighttrispvs: *mut c_uchar,
    /// bounds of the leafs
    out: Box3,
}

/// a stack of nodes, as large as in the C but not cleared
struct Stack<T> {
    nodes: MaybeUninit<[T; NODESTACK]>,
    len: usize,
}

impl<T: Copy> Stack<T> {
    #[inline(always)]
    fn new(root: T) -> Self {
        let mut s = Stack { nodes: MaybeUninit::uninit(), len: 0 };
        s.push(root);
        s
    }
    #[inline(always)]
    fn push(&mut self, node: T) {
        // every node pops one before it pushes, so the second child always has room
        debug_assert!(self.len < NODESTACK);
        // SAFETY: see above
        unsafe { (self.nodes.as_mut_ptr() as *mut T).add(self.len).write(node) };
        self.len += 1;
    }
    /// `first` is visited first; `second` is dropped if the stack is full
    #[inline(always)]
    fn push_both(&mut self, first: T, second: T) {
        if self.len < NODESTACK - 1 {
            self.push(second);
        }
        self.push(first);
    }
    #[inline(always)]
    fn pop(&mut self) -> Option<T> {
        self.len = self.len.checked_sub(1)?;
        // SAFETY: written by push
        Some(unsafe { *(self.nodes.as_ptr() as *const T).add(self.len) })
    }
}

/// `BoxOnPlaneSide` for a plane that isn't axial: bit 0 for the front, bit 1 for the back, 0 if something is NaN
#[inline(always)]
fn side_of_box(mins: &Vec3, maxs: &Vec3, n: &Vec3, dist: f32, signbits: c_int) -> u32 {
    let bits = if (0..8).contains(&signbits) { signbits } else { 0 };
    let dot = |bits: c_int| {
        let c = |j: usize| n[j] * if bits & (1 << j) != 0 { mins[j] } else { maxs[j] };
        c(0) + c(1) + c(2)
    };
    (dot(bits) >= dist) as u32 | ((dot(!bits) < dist) as u32) << 1
}

/// sets `count` bits from `first` on
unsafe fn set_bits(bits: *mut c_uchar, first: c_int, count: c_int) {
    let (mut i, end) = (first, first + count);
    while i < end && i & 7 != 0 {
        set_bit(bits, i);
        i += 1;
    }
    let bytes = ((end - i) >> 3).max(0);
    core::ptr::write_bytes(bits.add((i >> 3) as usize), 0xff, bytes as usize);
    i += bytes * 8;
    while i < end {
        set_bit(bits, i);
        i += 1;
    }
}

impl Info<'_> {
    /// adds a polygon to the occluders, or tests whether some of it is visible to the light
    unsafe fn svbsp(&self, points: *const f32, count: c_int, insert: bool) -> bool {
        (self.env.svbsp_add)(self.env.svbsp, count, points, insert as c_int, null(), null_mut(), 0) & 2 != 0
    }

    /// adds a leaf to the reduced light bounds and marks it as visible to the light
    #[inline(always)]
    unsafe fn add_leaf(&mut self, leaf: *const mleaf_t, bounds: &Box3) {
        self.out.mins = self.out.mins.min(bounds.mins);
        self.out.maxs = self.out.maxs.max(bounds.maxs);
        if !self.outleafpvs.is_null() {
            let index = leaf.offset_from(self.model.brush.data_leafs) as c_int;
            if !bit(self.outleafpvs, index) {
                set_bit(self.outleafpvs, index);
                *self.outleaflist.add(self.outnumleafs as usize) = index;
                self.outnumleafs += 1;
            }
        }
    }

    /// whether a triangle that is lit casts a shadow too
    #[inline(always)]
    fn casts(&self, t: &Triangle, flags: c_int, origin: V4) -> bool {
        // if the material is double sided we can't cull by direction.
        // front side casting occludes backfaces, so they are completely useless as both casters and lit polygons;
        // back side casting does not occlude anything so we can't cull lit polygons
        self.noocclusion || flags & mf::NOCULLFACE != 0 || t.faces(origin) == self.frontsidecasting
    }

    /// The triangles of a surface as occluders
    unsafe fn insert_surface(&mut self, index: c_int, flags: &mut Flags) {
        let surface = &*self.model.data_surfaces.offset(index as isize);
        let bounds = Box3::new(&surface.mins, &surface.maxs);
        if surface.texture.is_null() || !self.light.overlaps(&bounds) || flags.get(self.env, surface.texture) & mf::NOSHADOW != 0 {
            return;
        }
        let inside = self.light.contains(&bounds);
        for t in surface.num_firsttriangle..surface.num_firsttriangle + surface.num_triangles {
            let triangle = Triangle::load(&self.model.surfmesh, t);
            if inside || self.light.overlaps_triangle(&triangle) {
                self.svbsp(triangle.points().as_ptr() as *const f32, 3, true);
            }
        }
    }

    /// The triangles of a surface that the light reaches
    unsafe fn light_surface(&mut self, index: c_int, surface: &msurface_t, flags: &mut Flags) {
        let bounds = Box3::new(&surface.mins, &surface.maxs);
        if !self.light.overlaps(&bounds) {
            return;
        }
        let flags = flags.get(self.env, surface.texture);
        let castshadow = flags & mf::NOSHADOW == 0;
        let inside = self.light.contains(&bounds);
        let (first, count) = (surface.num_firsttriangle, surface.num_triangles);
        let test = self.occluders == Occluders::Test;
        let mut added = false;
        if inside && !test {
            // all of them are lit
            added = count > 0;
            set_bits(self.outlighttrispvs, first, count);
            if !castshadow {
            } else if self.noocclusion || flags & mf::NOCULLFACE != 0 {
                set_bits(self.outshadowtrispvs, first, count);
            } else {
                let origin = V4::load3(self.origin.as_ptr());
                for t in first..first + count {
                    if Triangle::load(&self.model.surfmesh, t).faces(origin) == self.frontsidecasting {
                        set_bit(self.outshadowtrispvs, t);
                    }
                }
            }
        } else {
            let origin = V4::load3(self.origin.as_ptr());
            for t in first..first + count {
                let triangle = Triangle::load(&self.model.surfmesh, t);
                if !inside && !self.light.overlaps_triangle(&triangle) || test && !self.svbsp(triangle.points().as_ptr() as *const f32, 3, false) {
                    continue;
                }
                // we don't omit triangles from lighting even if they are backfacing, because when using shadowmapping
                // they are often not fully occluded on the horizon of an edge
                set_bit(self.outlighttrispvs, t);
                added = true;
                if castshadow && self.casts(&triangle, flags, origin) {
                    set_bit(self.outshadowtrispvs, t);
                }
            }
        }
        if added {
            *self.outsurfacelist.add(self.outnumsurfaces as usize) = index;
            self.outnumsurfaces += 1;
        }
    }

    /// `R_Q1BSP_RecursiveGetLightInfo_BSP`: walks the leafs in the box of the light, with their surfaces if `surfaces`
    unsafe fn walk_bsp(&mut self, surfaces: bool) {
        let mut stack = Stack::new(self.model.brush.data_nodes);
        let mut flags = Flags::NONE;
        while let Some(node) = stack.pop() {
            let plane = (*node).plane;
            if !plane.is_null() {
                let [front, back] = (*node).children;
                let nd = (*plane).__bindgen_anon_1.__bindgen_anon_1;
                let axis = (*plane).type_ as usize;
                // the side of the light comes first because the svbsp building prefers it
                let (side, infront);
                if axis < 3 {
                    // axial planes can be processed much more quickly
                    side = if self.lightmins[axis] > nd.dist {
                        1
                    } else if self.lightmaxs[axis] < nd.dist {
                        2
                    } else {
                        3
                    };
                    infront = self.origin[axis] >= nd.dist;
                } else {
                    side = side_of_box(&self.lightmins, &self.lightmaxs, &nd.normal, nd.dist, (*plane).signbits);
                    let (o, n) = (&self.origin, &nd.normal);
                    // not the distance to the plane, but the order has to stay as it was (PlaneDist, not PlaneDiff)
                    infront = o[0] * n[0] + o[1] * n[1] + o[2] * n[2] >= 0.0;
                }
                match side {
                    1 => stack.push(front),
                    2 => stack.push(back),
                    // the stack is last in, first out: this is the order of the C, which pushes the near side first
                    3 if infront => stack.push_both(back, front),
                    3 => stack.push_both(front, back),
                    _ => {} // NAN bounding box
                }
                continue;
            }

            let leaf = &*(node as *const mleaf_t);
            if !self.pvs.is_null() && !bit(self.pvs, leaf.clusterindex) {
                continue;
            }
            let bounds = Box3::new(&leaf.mins, &leaf.maxs);
            if !self.light.overlaps(&bounds) || self.frustum.cull(&leaf.mins, &leaf.maxs) {
                continue;
            }
            // we can occlusion test the leaf by checking if all of its portals are occluded (unless the light is in this
            // leaf - but that was already handled by the caller)
            if self.occluders != Occluders::None && !leaf.portals.is_null() && !self.any_portal_visible(leaf.portals) {
                continue;
            }
            self.add_leaf(leaf, &bounds);
            if !surfaces {
                continue;
            }
            for i in 0..leaf.numleafsurfaces.max(0) as usize {
                let index = *leaf.firstleafsurface.add(i);
                if bit(self.outsurfacepvs, index) {
                    continue;
                }
                if self.occluders == Occluders::Insert {
                    set_bit(self.outsurfacepvs, index);
                    self.insert_surface(index, &mut flags);
                } else {
                    let surface = &*self.model.data_surfaces.offset(index as isize);
                    if !surface.texture.is_null() {
                        set_bit(self.outsurfacepvs, index);
                        self.light_surface(index, surface, &mut flags);
                    }
                }
            }
        }
    }

    unsafe fn any_portal_visible(&self, mut portal: *const mportal_t) -> bool {
        while !portal.is_null() {
            if self.svbsp((*portal).points as *const f32, (*portal).numpoints, false) {
                return true;
            }
            portal = (*portal).next;
        }
        false
    }

    /// `R_Q1BSP_RecursiveGetLightInfo_BIH`: the triangles in the box of the light. The leafs of the BSP are not in this
    /// tree, so `walk_bsp` has to mark them for the culling of entities.
    unsafe fn walk_bih(&mut self, bih: &bih_t) {
        let origin = V4::load3(self.origin.as_ptr());
        let mut textureflags = Flags::NONE;
        let mut stack = Stack::new(bih.rootnode);
        while let Some(number) = stack.pop() {
            let node = &*bih.nodes.offset(number as isize);
            if node.type_ as c_uint != bih_nodetype_e::BIH_UNORDERED as c_uint {
                let axis = node.type_ as usize;
                let split = &node.__bindgen_anon_1.__bindgen_anon_1;
                let front = self.lightmaxs[axis] >= split.frontmin;
                if self.lightmins[axis] <= split.backmax {
                    if front {
                        stack.push_both(split.back, split.front);
                    } else {
                        stack.push(split.back);
                    }
                } else if front {
                    stack.push(split.front);
                }
                continue;
            }
            for &child in node.__bindgen_anon_1.children.iter().take_while(|&&c| c >= 0) {
                let leaf = &*bih.leafs.add(child as usize);
                if leaf.type_ as c_uint != bih_leaftype_e::BIH_RENDERTRIANGLE as c_uint {
                    continue;
                }
                if !self.light.overlaps(&Box3::new(&leaf.mins, &leaf.maxs)) || self.frustum.cull(&leaf.mins, &leaf.maxs) {
                    continue;
                }
                let index = leaf.surfaceindex;
                let texture = (*self.model.data_surfaces.offset(index as isize)).texture;
                if texture.is_null() {
                    continue;
                }
                let flags = textureflags.get(self.env, texture);
                let t = leaf.itemindex;
                let triangle = Triangle::load(&self.model.surfmesh, t);
                if self.occluders == Occluders::Test && !self.svbsp(triangle.points().as_ptr() as *const f32, 3, false) {
                    continue;
                }
                set_bit(self.outlighttrispvs, t);
                if flags & mf::NOSHADOW == 0 && self.casts(&triangle, flags, origin) {
                    set_bit(self.outshadowtrispvs, t);
                }
                if !bit(self.outsurfacepvs, index) {
                    set_bit(self.outsurfacepvs, index);
                    *self.outsurfacelist.add(self.outnumsurfaces as usize) = index;
                    self.outnumsurfaces += 1;
                }
            }
        }
    }

    unsafe fn clear(&self) {
        clear_bits(self.outleafpvs, self.model.brush.num_leafs);
        clear_bits(self.outsurfacepvs, self.model.num_surfaces);
        clear_bits(self.outshadowtrispvs, self.model.surfmesh.num_triangles);
        clear_bits(self.outlighttrispvs, self.model.surfmesh.num_triangles);
    }

    /// makes the tree of everything that casts a shadow
    unsafe fn build_occluders(&mut self) {
        let env = self.env;
        let tree = env.svbsp;
        let origin = self.origin;
        let alloc = |n: c_int| (env.framedata_alloc)(n as usize * size_of::<SvbspNode>()) as *mut SvbspNode;
        (*tree).maxnodes = (*tree).maxnodes.max(1 << 12);
        (*tree).nodes = alloc((*tree).maxnodes);
        self.occluders = Occluders::Insert;
        loop {
            (env.svbsp_init)(tree, origin.as_ptr(), (*tree).maxnodes, (*tree).nodes);
            self.walk_bsp(true);
            // if that failed, retry with more nodes, but an upper limit is imposed
            if (*tree).ranoutofnodes == 0 || (*tree).maxnodes >= 2 << 22 {
                break;
            }
            (*tree).maxnodes *= 2;
            (*tree).nodes = alloc((*tree).maxnodes);
        }
        // now clear the visibility arrays because we need to redo it
        self.outnumleafs = 0;
        self.outnumsurfaces = 0;
        self.clear();
        self.occluders = Occluders::Test;
    }

    /// `R_Q1BSP_CallRecursiveGetLightInfo`
    unsafe fn walk(&mut self, svbsp: bool) {
        let env = self.env;
        if svbsp {
            self.build_occluders();
        }

        // we HAVE to mark the leaf the light is in as lit, because portals are irrelevant to a leaf that the light source
        // is inside of (and they are all facing away, too)
        let mut node = self.model.brush.data_nodes;
        while !(*node).plane.is_null() {
            let plane = &*(*node).plane;
            let nd = plane.__bindgen_anon_1.__bindgen_anon_1;
            let (o, n) = (&self.origin, &nd.normal);
            let d = if plane.type_ < 3 { o[plane.type_ as usize] } else { o[0] * n[0] + o[1] * n[1] + o[2] * n[2] };
            node = (*node).children[(d < nd.dist) as usize];
        }
        let leaf = &*(node as *const mleaf_t);
        self.add_leaf(leaf, &Box3::new(&leaf.mins, &leaf.maxs));

        // use BIH culling on single leaf maps (generally this only happens if running a model as a map), otherwise use BSP
        // culling to make use of vis data
        let usebih = *env.usebihculling;
        let model = self.model;
        if usebih > 0 && (usebih == 2 || model.brush.num_leafs == 1) && !model.render_bih.leafs.is_null() {
            self.walk_bsp(false);
            self.walk_bih(&model.render_bih);
        } else {
            self.walk_bsp(true);
        }
        // we're using temporary framedata memory, so this pointer will be invalid soon, clear it
        let tree = env.svbsp;
        (*tree).nodes = null_mut();
        if *env.developer_extra != 0 && svbsp {
            let [or, oa, ofr, ofa, qr, qa, qfr, qfa] = (*tree).stats;
            (env.dprintf)(c"GetLightInfo: svbsp built with %i nodes, polygon stats:\n".as_ptr(), (*tree).numnodes);
            (env.dprintf)(c"occluders: %i accepted, %i rejected, %i fragments accepted, %i fragments rejected.\n".as_ptr(), oa, or, ofa, ofr);
            (env.dprintf)(c"queries  : %i accepted, %i rejected, %i fragments accepted, %i fragments rejected.\n".as_ptr(), qa, qr, qfa, qfr);
        }
    }
}

unsafe fn clear_bits(bits: *mut c_uchar, count: c_int) {
    core::ptr::write_bytes(bits, 0, ((count + 7) >> 3).max(0) as usize);
}

/// Sorts surfaces by texture for faster rendering, then by number.
unsafe fn sort_by_texture(surfaces: *const msurface_t, list: &mut [c_int]) {
    const FEW: usize = 1024;
    let texture = |i: c_int| (*surfaces.offset(i as isize)).texture as usize;
    if list.len() > FEW {
        list.sort_unstable_by_key(|&i| (texture(i), i));
        return;
    }
    // each surface is looked at only once
    let mut keys: MaybeUninit<[(usize, c_int); FEW]> = MaybeUninit::uninit();
    let keys = keys.as_mut_ptr() as *mut (usize, c_int);
    for (n, &i) in list.iter().enumerate() {
        keys.add(n).write((texture(i), i));
    }
    let keys = core::slice::from_raw_parts_mut(keys, list.len());
    keys.sort_unstable();
    for (i, k) in list.iter_mut().zip(keys) {
        *i = k.1;
    }
}

/// `R_Mod_GetLightInfo`
///
/// # Safety
/// `env` as the engine sets it up; the arrays have room for everything in the entity's model.
#[no_mangle]
pub unsafe extern "C" fn xrs_surf_lightinfo(
    env: *const Env, ent: *const entity_render_t, relativelightorigin: *const Vec3, lightradius: f32, outmins: *mut Vec3, outmaxs: *mut Vec3, outleaflist: *mut c_int,
    outleafpvs: *mut c_uchar, outnumleafspointer: *mut c_int, outsurfacelist: *mut c_int, outsurfacepvs: *mut c_uchar, outnumsurfacespointer: *mut c_int,
    outshadowtrispvs: *mut c_uchar, outlighttrispvs: *mut c_uchar, visitingleafpvs: *mut c_uchar, numfrustumplanes: c_int, frustumplanes: *const mplane_t, noocclusion: bool,
) {
    let env = &*env;
    let origin = *relativelightorigin;
    let lightmins = origin.map(|o| o - lightradius);
    let lightmaxs = origin.map(|o| o + lightradius);
    let model = (*ent).model;
    if model.is_null() {
        *outmins = lightmins;
        *outmaxs = lightmaxs;
        *outnumleafspointer = 0;
        *outnumsurfacespointer = 0;
        return;
    }
    let frontsidecasting = *env.frontsidecasting != 0;
    let noocclusion = noocclusion || !frontsidecasting;
    let compiling = !(*env.compilingrtlight).is_null();
    let mut info = Info {
        env,
        model: &*model,
        origin,
        lightmins,
        lightmaxs,
        light: Box3::new(&lightmins, &lightmaxs),
        // a light that is compiled is not only seen from here
        frustum: Planes::new(frustumplanes, numfrustumplanes, NONE, compiling || *env.r_trippy != 0),
        pvs: null(),
        noocclusion,
        frontsidecasting,
        occluders: Occluders::None,
        outleaflist,
        outleafpvs,
        outnumleafs: 0,
        outsurfacelist,
        outsurfacepvs,
        outnumsurfaces: 0,
        outshadowtrispvs,
        outlighttrispvs,
        out: Box3::new(&origin, &origin),
    };
    clear_bits(visitingleafpvs, info.model.brush.num_leafs);
    info.clear();
    if let (Some(getpvs), false) = ((*model).brush.GetPVS, noocclusion) {
        info.pvs = getpvs(model, origin.as_ptr());
    }
    (env.activate)(*env.worldentity, false, false, false);

    let portals = !noocclusion && !(*model).brush.data_portals.is_null();
    let exact = if !portals {
        None
    } else if compiling && *env.compileportalculling != 0 {
        // use portal recursion for exact light volume culling, and exact surface checking
        Some(true)
    } else if *env.dlight_portalculling != 0 {
        // use portal recursion for exact light volume culling, but not the expensive exact surface checking
        Some(*env.dlight_portalculling >= 2)
    } else {
        None
    };
    let (mut boundsmins, mut boundsmaxs) = (origin, origin);
    if let Some(exact) = exact {
        (env.portal_visibility)(
            model, origin.as_ptr(), outleaflist, outleafpvs, &mut info.outnumleafs, outsurfacelist, outsurfacepvs, &mut info.outnumsurfaces, null(), 0, exact as c_int,
            lightmins.as_ptr(), lightmaxs.as_ptr(), boundsmins.as_mut_ptr(), boundsmaxs.as_mut_ptr(), outshadowtrispvs, outlighttrispvs, visitingleafpvs,
        );
    } else {
        // recurse the bsp tree, checking leafs and surfaces for visibility, optionally using svbsp for exact culling of
        // compiled lights (or if the user enables dlight svbsp culling, which is mostly for debugging not actual use)
        let svbsp = if compiling { *env.compilesvbsp } else { *env.dlight_svbspculling };
        info.walk(!noocclusion && svbsp != 0);
        (boundsmins, boundsmaxs) = (info.out.mins.xyz(), info.out.maxs.xyz());
    }

    (*env.rsurface).entity = null_mut(); // used only by R_GetCurrentTexture and RSurf_ActiveModelEntity

    // limit combined leaf box to light boundaries
    for i in 0..3 {
        (*outmins)[i] = max(boundsmins[i] - 1.0, lightmins[i]);
        (*outmaxs)[i] = min(boundsmaxs[i] + 1.0, lightmaxs[i]);
    }
    *outnumleafspointer = info.outnumleafs;
    *outnumsurfacespointer = info.outnumsurfaces;

    if *env.sortsurfaces != 0 && info.outnumsurfaces > 1 {
        sort_by_texture((*model).data_surfaces, core::slice::from_raw_parts_mut(outsurfacelist, info.outnumsurfaces as usize));
    }
}

const _: () = assert!(size_of::<mvertex_t>() == size_of::<Vec3>());
