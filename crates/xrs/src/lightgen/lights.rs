// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The lights of the map, each with its shadows as a tree of planes (svbsp.c).

use super::env::Env;
use crate::material::env::material as mf;
use crate::surf::env::{Svbsp, SvbspNode};
use crate::sys::model_t;
use core::ffi::{c_int, c_void};
use core::mem::{size_of, zeroed};
use core::ptr::{null, null_mut};

/// What is needed of a light that shines on a point
#[repr(C)]
pub struct Light {
    pub color: [f32; 3],
    pub iradius: f32,
    /// null if nothing casts shadows, or if the shadows are too complex
    pub nodes: *mut SvbspNode,
}

/// All lights. Which of them reach a point is found with the first array alone.
pub struct Lights {
    /// origin, radius * radius
    pub spheres: *mut [f32; 4],
    pub lights: *mut Light,
    pub count: usize,
}

/// the trees start with this many nodes, and give up after two times 16 times as many
const NODES: c_int = 1 << 14;
const MAXNODES: c_int = 1 << 22;

/// `Mod_GenerateLightmaps_CreateLights_ComputeSVBSP_InsertSurfaces`
unsafe fn insert_surfaces(env: &Env, model: &model_t, tree: &mut Svbsp, mins: &[f32; 3], maxs: &[f32; 3]) {
    let vertices = model.surfmesh.data_vertex3f as *const [f32; 3];
    for i in model.submodelsurfaces_start as isize..model.submodelsurfaces_end as isize {
        let surface = &*model.data_surfaces.offset(i);
        if !(0..3).all(|k| surface.mins[k] <= maxs[k] && surface.maxs[k] >= mins[k]) {
            continue;
        }
        if surface.texture.as_ref().is_none_or(|t| t.basematerialflags & mf::NOSHADOW != 0) {
            continue;
        }
        let elements = (model.surfmesh.data_element3i as *const [c_int; 3]).wrapping_offset(surface.num_firsttriangle as isize);
        for t in 0..surface.num_triangles.max(0) as usize {
            let triangle = (*elements.add(t)).map(|e| *vertices.offset(e as isize));
            (env.svbsp_add)(tree, 3, triangle[0].as_ptr(), 1, null(), null_mut(), 0);
        }
    }
}

/// `Mod_GenerateLightmaps_CreateLights_ComputeSVBSP`: the nodes of the tree
unsafe fn shadows(env: &Env, model: &model_t, origin: &[f32; 3], radius: f32) -> *mut SvbspNode {
    let mins = origin.map(|o| o - radius);
    let maxs = origin.map(|o| o + radius);
    let mut maxnodes = NODES;
    while maxnodes <= MAXNODES {
        let nodes = (env.alloc)(*env.tempmempool, maxnodes as usize * size_of::<SvbspNode>()) as *mut SvbspNode;
        let mut tree: Svbsp = zeroed();
        (env.svbsp_init)(&mut tree, origin.as_ptr(), maxnodes, nodes);
        insert_surfaces(env, model, &mut tree, &mins, &maxs);
        if tree.ranoutofnodes == 0 {
            // only keep the part in use
            let count = tree.numnodes.max(0) as usize;
            let mut kept = null_mut();
            if count > 0 {
                kept = (env.alloc)(*env.tempmempool, count * size_of::<SvbspNode>()) as *mut SvbspNode;
                core::ptr::copy_nonoverlapping(nodes, kept, count);
            }
            (env.free)(nodes as *mut c_void);
            return kept;
        }
        (env.free)(nodes as *mut c_void);
        maxnodes *= 16;
    }
    null_mut()
}

impl Lights {
    /// `Mod_GenerateLightmaps_CreateLights`
    pub unsafe fn new(env: &Env, model: &model_t) -> Lights {
        let (mut origin, mut radius, mut color) = ([0f32; 3], 0f32, [0f32; 3]);
        let mut count = 0;
        for index in 0.. {
            let result = (env.lightinfo)(index, origin.as_mut_ptr(), &mut radius, color.as_mut_ptr());
            if result < 0 {
                break;
            }
            count += (result > 0) as usize;
        }
        let mut lights = Lights { spheres: null_mut(), lights: null_mut(), count: 0 };
        if count == 0 {
            return lights;
        }
        lights.spheres = (env.alloc)(*env.tempmempool, count * size_of::<[f32; 4]>()) as *mut [f32; 4];
        lights.lights = (env.alloc)(*env.tempmempool, count * size_of::<Light>()) as *mut Light;
        for index in 0.. {
            let result = (env.lightinfo)(index, origin.as_mut_ptr(), &mut radius, color.as_mut_ptr());
            if result < 0 || lights.count == count {
                break;
            }
            if result > 0 {
                lights.spheres.add(lights.count).write([origin[0], origin[1], origin[2], radius * radius]);
                lights.lights.add(lights.count).write(Light { color, iradius: 1.0 / radius, nodes: shadows(env, model, &origin, radius) });
                lights.count += 1;
            }
        }
        lights
    }

    /// `Mod_GenerateLightmaps_DestroyLights`
    pub unsafe fn destroy(self, env: &Env) {
        for i in 0..self.count {
            let nodes = (*self.lights.add(i)).nodes;
            if !nodes.is_null() {
                (env.free)(nodes as *mut c_void);
            }
        }
        if !self.lights.is_null() {
            (env.free)(self.spheres as *mut c_void);
            (env.free)(self.lights as *mut c_void);
        }
    }
}
