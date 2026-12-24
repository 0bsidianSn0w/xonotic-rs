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

//! OBJ files used as maps: text with vertices, and polygons that use them.

use super::submodels::rotated_bounds;
use super::whole;
use crate::netchan::text::atoi;
use crate::q3load::faces::extend;
use crate::q3load::lump::*;
use crate::q3shader::number::parse_double;
use crate::sys::{model_t, msurface_s, texture_s};
use core::ffi::{c_char, c_int, c_uchar, CStr};
use core::ops::Range;
use std::collections::HashMap;

const MAX_QPATH: usize = 128;
/// Submodels are numbered by the file and take memory each, also those without anything in them.
const MAX_SUBMODELS: c_int = 65536;

/// xrs_obj_t of model_brush.c: what the C needs to load the textures and set up the submodels. Both arrays are
/// temporary memory that it frees.
#[repr(C)]
pub struct Object {
    pub texturenames: *mut [c_char; MAX_QPATH],
    /// the first surface of each submodel, and one more for the end
    pub firstsurface: *mut c_int,
    pub numtextures: c_int,
}

#[derive(Clone, Copy, Default)]
struct Vertex {
    v: [f32; 3],
    vn: [f32; 3],
    vt: [f32; 2],
}

impl Vertex {
    fn values(&self) -> [f32; 8] {
        let Vertex { v, vn, vt } = self;
        [v[0], v[1], v[2], vn[0], vn[1], vn[2], vt[0], vt[1]]
    }

    fn same(&self, other: &Vertex) -> bool {
        self.values() == other.values()
    }
}

/// a line of the file that makes a polygon
struct Polygon {
    submodel: c_int,
    texture: c_int,
    corners: Range<u32>,
}

/// what is in the file
struct Scene {
    mins: [f32; 3],
    maxs: [f32; 3],
    corners: Vec<Vertex>,
    polygons: Vec<Polygon>,
    triangles: usize,
    submodels: c_int,
    textures: Vec<[u8; MAX_QPATH]>,
}

/// the words of a line. As char is signed, control characters and everything that isn't ASCII ends a word, too, but
/// only spaces and tabs are skipped before one.
struct Words<'a>(&'a [u8]);

impl<'a> Iterator for Words<'a> {
    type Item = &'a [u8];

    #[inline(always)]
    fn next(&mut self) -> Option<&'a [u8]> {
        let blank = self.0.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
        let line = &self.0[blank..];
        if line.is_empty() {
            return None;
        }
        let len = line.iter().take_while(|&&c| c as i8 > b' ' as i8).count();
        self.0 = line.get(len + 1..).unwrap_or(&[]);
        Some(&line[..len])
    }
}

/// atof of a word in the text, whose character after it can't be a part of the number
unsafe fn number(word: Option<&[u8]>) -> f64 {
    match word {
        Some(w) if !w.is_empty() => parse_double(w.as_ptr() as *const c_char),
        _ => 0.0,
    }
}

/// the texture with a name (which is longer than what is stored if it doesn't fit)
fn texture<'a>(names: &mut HashMap<&'a [u8], c_int>, textures: &mut Vec<[u8; MAX_QPATH]>, name: &'a [u8]) -> c_int {
    if let Some(&t) = names.get(name) {
        return t;
    }
    let number = textures.len() as c_int;
    let short = &name[..name.len().min(MAX_QPATH - 1)];
    names.entry(short).or_insert(number);
    let mut stored = [0; MAX_QPATH];
    stored[..short.len()].copy_from_slice(short);
    textures.push(stored);
    number
}

/// Reads the text, which has a zero at the end. `swap`: the second axis is up
unsafe fn parse(text: &[u8], modelname: &[u8], swap: bool) -> Scene {
    let mut scene = Scene { mins: [0.0; 3], maxs: [0.0; 3], corners: Vec::new(), polygons: Vec::new(), triangles: 0, submodels: 1, textures: Vec::new() };
    let mut names = HashMap::new();
    // Numbers in the file start at 1. Element 0 exists as soon as there are any, and is zero.
    let (mut vs, mut vts, mut vns) = (Vec::new(), Vec::new(), Vec::new());
    let vector = |words: &mut Words| {
        let [a, b, c] = [0; 3].map(|_| number(words.next()) as f32);
        if swap { [a, c, b] } else { [a, b, c] }
    };
    fn push<T: Default>(all: &mut Vec<T>, x: T) {
        if all.is_empty() {
            all.push(T::default());
        }
        all.push(x);
    }

    let mut current = Vertex::default();
    let (mut submodel, mut texturenumber) = (0, 0);
    let mut rest = text;
    while !rest.is_empty() {
        let len = rest.iter().take_while(|&&c| c != b'\r' && c != b'\n').count();
        let mut words = Words(&rest[..len]);
        rest = &rest[len..];
        rest = rest.strip_prefix(b"\r").unwrap_or(rest);
        rest = rest.strip_prefix(b"\n").unwrap_or(rest);
        match words.next() {
            Some(b"v") => push(&mut vs, vector(&mut words)),
            Some(b"vn") => push(&mut vns, vector(&mut words)),
            Some(b"vt") => {
                let [s, t] = [0; 2].map(|_| number(words.next()));
                push(&mut vts, [s as f32, (1.0 - t) as f32]);
            }
            Some(b"f") => {
                if scene.textures.is_empty() {
                    texturenumber = texture(&mut names, &mut scene.textures, modelname);
                }
                let first = scene.corners.len();
                for word in words {
                    // position, texture coordinates and normal, like 1/2/3 or 1//3 or 1. One that doesn't exist is that
                    // of the corner before. (Negative numbers should count from the end, but are nothing in the C.)
                    let mut parts = word.splitn(3, |&c| c == b'/');
                    let mut index = || parts.next().map_or(0, atoi) as u32 as usize;
                    let (i, j, k) = (index(), index(), index());
                    if let Some(&v) = vs.get(i) {
                        current.v = v;
                    }
                    if let Some(&vt) = vts.get(j) {
                        current.vt = vt;
                    }
                    if let Some(&vn) = vns.get(k) {
                        current.vn = vn;
                    }
                    let corner = scene.corners.len() - first;
                    // (so the first two corners of the first triangle don't count)
                    if scene.triangles + corner.saturating_sub(2) == 0 {
                        (scene.mins, scene.maxs) = (current.v, current.v);
                    } else {
                        extend(&mut scene.mins, &mut scene.maxs, &current.v);
                    }
                    scene.corners.push(current);
                }
                let count = scene.corners.len() - first;
                if count < 3 {
                    scene.corners.truncate(first);
                } else {
                    scene.triangles += count - 2;
                    scene.polygons.push(Polygon { submodel, texture: texturenumber, corners: first as u32..scene.corners.len() as u32 });
                }
            }
            Some(b"o" | b"g") => {
                submodel = crate::msg::write::c_int_f64(number(words.next()));
                scene.submodels = scene.submodels.max(submodel.wrapping_add(1));
            }
            Some(b"usemtl") => texturenumber = texture(&mut names, &mut scene.textures, words.next().unwrap_or(&[])),
            _ => {}
        }
    }
    scene
}

/// finds vertices that are the same, among those of one surface
struct Merger {
    /// the last vertex with each hash; more than there are if none
    heads: Vec<u32>,
    /// the one before with the same hash, for each vertex
    next: Vec<u32>,
    vertices: Vec<Vertex>,
}

const NONE: u32 = u32::MAX;

impl Merger {
    /// The number of the vertex, which is added if there is none like it from number `first` on.
    fn add(&mut self, vertex: &Vertex, first: u32) -> u32 {
        // (adding zero makes -0 the same as 0)
        let hash = vertex.values().iter().fold(0u64, |h, x| (h.rotate_left(5) ^ (x + 0.0).to_bits() as u64).wrapping_mul(0x517c_c1b7_2722_0a95));
        let head = &mut self.heads[(hash >> 32) as usize & (self.next.capacity().next_power_of_two() - 1)];
        let mut i = *head;
        while i != NONE && i >= first {
            if self.vertices[i as usize].same(vertex) {
                return i;
            }
            i = self.next[i as usize];
        }
        let number = self.vertices.len() as u32;
        self.vertices.push(*vertex);
        self.next.push(*head);
        *head = number;
        number
    }
}

/// The first half of Mod_OBJ_Load: everything that's in the file. The surfaces get the number of their texture as
/// pointer, for the C to replace.
///
/// Different from the C: lines and words per line have no limit (the C has buffers for 1023 characters and 512 words,
/// and writes past them); the textures get as much memory as there are textures (it has some for each surface, even
/// when there are fewer of those); more than 65536 submodels are an error.
///
/// # Safety
/// `loader` valid, for a file with a zero after it; `out` valid; the number of skins of the model is set.
#[no_mangle]
pub unsafe extern "C" fn xrs_obj_load(loader: *const Loader, swap: bool, out: *mut Object) {
    (*loader).run(|l| {
        let model = l.model;
        let text = whole(l);
        let text = &text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())];
        let scene = parse(text, CStr::from_ptr(l.name()).to_bytes(), swap);
        if scene.submodels > MAX_SUBMODELS {
            return number_error(c"Mod_OBJ_Load: too many submodels (%i)", [scene.submodels]);
        }
        // (vertices are 14 floats)
        if scene.triangles > c_int::MAX as usize / 3 / 56 {
            return map_error(c"Mod_OBJ_Load: too many triangles in %s");
        }
        let brush = &raw mut (*model).brush;
        (*brush).numsubmodels = scene.submodels;
        ((*model).normalmins, (*model).normalmaxs) = (scene.mins, scene.maxs);
        rotated_bounds(model);

        // a surface for each texture in each submodel, with its polygons in the order of the file
        let mut order: Vec<&Polygon> = scene.polygons.iter().filter(|p| p.submodel >= 0 && p.submodel < scene.submodels).collect();
        let key = |p: &Polygon| (p.submodel, p.texture);
        if !order.is_sorted_by_key(|p| key(p)) {
            order.sort_by_key(|p| key(p));
        }
        let mesh = &raw mut (*model).surfmesh;
        (*mesh).data_element3i = l.alloc(scene.triangles * 3);
        let elements = slice_mut((*mesh).data_element3i, scene.triangles as c_int * 3);
        let firstsurface = (l.alloc)(l.temppool, (scene.submodels as usize + 1) * size_of::<c_int>()) as *mut c_int;
        let num_surfaces = order.chunk_by(|a, b| key(a) == key(b)).count();
        (*model).data_surfaces = l.alloc::<msurface_s>(num_surfaces);
        (*model).num_surfaces = num_surfaces as c_int;

        let mut merger = Merger { heads: Vec::new(), next: Vec::with_capacity(scene.corners.len().max(1)), vertices: Vec::with_capacity(scene.corners.len()) };
        merger.heads = vec![NONE; merger.next.capacity().next_power_of_two()];
        // the vertex of each corner, once it has one
        let mut numbers = vec![NONE; scene.corners.len()];
        let mut done = 0;
        let mut submodel = 0;
        for (s, polygons) in order.chunk_by(|a, b| key(a) == key(b)).enumerate() {
            let surface = &mut *(*model).data_surfaces.add(s);
            while submodel <= polygons[0].submodel {
                *firstsurface.add(submodel as usize) = s as c_int;
                submodel += 1;
            }
            let first = merger.vertices.len() as u32;
            let firstelement = done;
            surface.texture = core::ptr::without_provenance_mut::<texture_s>(polygons[0].texture as usize);
            let start = scene.corners[polygons[0].corners.start as usize].v;
            (surface.mins, surface.maxs) = (start, start);
            for Range { start, end } in polygons.iter().map(|p| p.corners.clone()) {
                for c in start + 2..end {
                    let (b, c) = if swap { (c - 1, c) } else { (c, c - 1) };
                    for corner in [start, b, c].map(|c| c as usize) {
                        let vertex = &scene.corners[corner];
                        extend(&mut surface.mins, &mut surface.maxs, &vertex.v);
                        // (one with a NaN isn't even like itself)
                        if numbers[corner] == NONE || !vertex.same(vertex) {
                            numbers[corner] = merger.add(vertex, first);
                        }
                        elements[done] = numbers[corner] as c_int;
                        done += 1;
                    }
                }
            }
            surface.num_firstvertex = first as c_int;
            surface.num_vertices = merger.vertices.len() as c_int - first as c_int;
            surface.num_firsttriangle = firstelement as c_int / 3;
            surface.num_triangles = (done - firstelement) as c_int / 3;
        }
        for n in submodel..=scene.submodels {
            *firstsurface.add(n as usize) = num_surfaces as c_int;
        }

        // storage for the rest of the mesh
        let vertices = &merger.vertices;
        let (skins, numtextures) = ((*model).numskins as usize, scene.textures.len());
        let texturesize = num_surfaces.max(numtextures) * skins * size_of::<texture_s>();
        let short = if vertices.len() <= 65536 { scene.triangles * 3 } else { 0 };
        let submodelsize = scene.submodels as usize * size_of::<*mut model_t>();
        let size = submodelsize + num_surfaces * 4 + texturesize + scene.triangles * 12 + short * 2 + vertices.len() * 56;
        let mut data = l.alloc::<c_uchar>(size);
        let mut take = |bytes: usize| {
            let p = data;
            data = data.add(bytes);
            p
        };
        (*brush).submodels = take(submodelsize) as *mut *mut model_t;
        (*model).modelsurfaces_sorted = take(num_surfaces * 4) as *mut c_int;
        (*model).data_textures = take(texturesize) as *mut texture_s;
        (*model).num_textures = (numtextures * skins) as c_int;
        (*model).num_texturesperskin = numtextures as c_int;
        (*mesh).num_vertices = vertices.len() as c_int;
        (*mesh).num_triangles = scene.triangles as c_int;
        (*mesh).data_vertex3f = take(vertices.len() * 12) as *mut f32;
        (*mesh).data_svector3f = take(vertices.len() * 12) as *mut f32;
        (*mesh).data_tvector3f = take(vertices.len() * 12) as *mut f32;
        (*mesh).data_normal3f = take(vertices.len() * 12) as *mut f32;
        (*mesh).data_texcoordtexture2f = take(vertices.len() * 8) as *mut f32;
        for (i, vertex) in vertices.iter().enumerate() {
            *((*mesh).data_vertex3f as *mut [f32; 3]).add(i) = vertex.v;
            *((*mesh).data_normal3f as *mut [f32; 3]).add(i) = vertex.vn;
            *((*mesh).data_texcoordtexture2f as *mut [f32; 2]).add(i) = vertex.vt;
        }
        // 16 bit elements if possible
        if vertices.len() <= 65536 {
            (*mesh).data_element3s = take(short * 2) as *mut u16;
            for (i, &e) in elements.iter().enumerate() {
                *(*mesh).data_element3s.add(i) = e as u16;
            }
        }

        let texturenames = (l.alloc)(l.temppool, numtextures * MAX_QPATH) as *mut [c_char; MAX_QPATH];
        for (i, name) in scene.textures.iter().enumerate() {
            *texturenames.add(i) = name.map(|c| c as c_char);
        }
        *out = Object { texturenames, firstsurface, numtextures: numtextures as c_int };
        Ok(())
    })
}

/// The bounds of a submodel, from the vertices of its surfaces
///
/// # Safety
/// `model` is a loaded OBJ model, with the range of its surfaces set.
#[no_mangle]
pub unsafe extern "C" fn xrs_obj_submodelbounds(model: *mut model_t) {
    let (start, end) = ((*model).submodelsurfaces_start, (*model).submodelsurfaces_end);
    let mut bounds: Option<([f32; 3], [f32; 3])> = None;
    for i in start..end {
        let surface = &*(*model).data_surfaces.add(i as usize);
        let vertex3f = ((*model).surfmesh.data_vertex3f as *const [f32; 3]).add(surface.num_firstvertex as usize);
        for v in slice(vertex3f, surface.num_vertices) {
            let (mins, maxs) = bounds.get_or_insert((*v, *v));
            extend(mins, maxs, v);
        }
    }
    ((*model).normalmins, (*model).normalmaxs) = bounds.unwrap_or_default();
    rotated_bounds(model);
}
