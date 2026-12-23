// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/model_psk.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Unreal Engine ActorX models (PSK, animations in a PSA next to it): Mod_PSKMODEL_Load.

use super::blend::{shrink, Blends, Weights};
use super::dpm::{skeletal_size, take_skeletal};
use super::file::{File, Record, Records};
use super::matrix::{canonical_quat, from_origin_quat};
use super::mesh::{self, pose7s};
use super::{cmax, name, product, Loaded, Pieces};
use crate::sys::model_s;
use core::ffi::{c_char, c_int, CStr};

const FUNCTION: &CStr = c"Mod_PSKMODEL_Load";

// sizes of the records
const CHUNK: usize = 32;
const POINT: usize = 12;
const VERTEX: usize = 16;
const FACE: usize = 12;
const MATERIAL: usize = 88;
const BONE: usize = 120;
const WEIGHT: usize = 12;
const ANIM: usize = 168;
const KEY: usize = 32;

/// a chunk header: what follows is `count` records
struct Chunk<'a> {
    r: Record<'a>,
}

impl<'a> Chunk<'a> {
    fn is(&self, id: &CStr) -> bool {
        self.r.0.starts_with(id.to_bytes_with_nul())
    }
    fn id(&self) -> *const c_char {
        self.r.ptr(0)
    }
    fn count(&self) -> i32 {
        self.r.le(28)
    }

    /// Reads the header at `at` and says what is odd about it. The rest of a file that is too short for one is
    /// ignored (the C reads past the end).
    unsafe fn next(file: File<'a>, at: &mut usize, filename: *const c_char) -> Option<Chunk<'a>> {
        let c = Chunk { r: file.record(*at, CHUNK)? };
        *at += CHUNK;
        let (version, size, count) = (c.r.le(20), c.r.le(24), c.count());
        super::xrs_modload_dprintf(c"%s: %s %x: %i * %i = %i\n".as_ptr(), filename, c.id(), version, size, count, size.wrapping_mul(count));
        if ![0x1e83b9, 0x1e9179, 0x2e, 0x12f2bc, 0x12f2f0].contains(&version) {
            super::xrs_modload_printf(
                c"%s: chunk %s has unknown version %x (0x1e83b9, 0x1e9179, 0x2e, 0x12f2bc, 0x12f2f0 are currently supported), trying to load anyway!\n".as_ptr(),
                filename, c.id(), version,
            );
        }
        Some(c)
    }

    /// the records, which must be of `size` bytes
    unsafe fn records(&self, file: File<'a>, at: &mut usize, size: usize, filename: *const c_char) -> Option<Records<'a>> {
        if self.r.le(24) != size as i32 {
            super::xrs_modload_error(c"%s: %s has unsupported recordsize".as_ptr(), filename, self.id());
        }
        let records = file.records(*at, self.count(), size)?;
        *at += records.bytes().len();
        Some(records)
    }
}

/// Records with indices that count as 0 from a limit on: the number of things they refer to when they were read.
#[derive(Clone, Copy, Default)]
struct Indexed<'a> {
    records: Option<Records<'a>>,
    limit: i32,
    /// of the bones, for weights
    limit2: i32,
}

fn below(index: i32, limit: i32) -> i32 {
    if (0..limit).contains(&index) {
        index
    } else {
        0
    }
}

/// a quaternion at `offset`; the root bone is stored differently
fn quat(r: Record, offset: usize, root: bool) -> [f32; 4] {
    let [x, y, z, w] = r.le_floats(offset);
    if root {
        [x, -y, z, w]
    } else {
        [-x, -y, -z, w]
    }
}

/// what the chunks of both files contain
#[derive(Default)]
struct Contents<'a> {
    points: Option<Records<'a>>,
    vertices: Indexed<'a>,
    faces: Indexed<'a>,
    materials: Option<Records<'a>>,
    bones: Option<Records<'a>>,
    weights: Indexed<'a>,
    anims: Option<Records<'a>>,
    keys: Option<Records<'a>>,
}

fn count(r: Option<Records>) -> i32 {
    r.map_or(0, |r| r.iter().len() as i32)
}

impl<'a> Contents<'a> {
    fn face(r: Record, limit: i32) -> [i32; 3] {
        [0, 2, 4].map(|o| below(r.le_short(o) as u16 as i32, limit))
    }
    fn vertex_point(&self, r: Record) -> i32 {
        below(r.le_short(0) as u16 as i32, self.vertices.limit)
    }
    /// point and bone
    fn weight_indices(&self, r: Record) -> (i32, i32) {
        (below(r.le(4), self.weights.limit), below(r.le(8), self.weights.limit2))
    }

    /// Returns the last chunk's name, which one message wants.
    unsafe fn read_model(&mut self, file: File<'a>, m: *const model_s) -> Option<*const c_char> {
        let name = name(m);
        let mut last = c"".as_ptr();
        let mut at = 0;
        while let Some(chunk) = Chunk::next(file, &mut at, name) {
            last = chunk.id();
            if chunk.is(c"PNTS0000") {
                self.points = Some(chunk.records(file, &mut at, POINT, name)?);
            } else if chunk.is(c"VTXW0000") {
                let (records, limit) = (chunk.records(file, &mut at, VERTEX, name)?, count(self.points));
                for r in records.iter() {
                    let point = r.le_short(0) as u16 as i32;
                    if point >= limit {
                        super::xrs_modload_printf(c"%s: vtxw->pntsindex %i >= numpnts %i\n".as_ptr(), name, point, limit);
                    }
                }
                self.vertices = Indexed { records: Some(records), limit, limit2: 0 };
            } else if chunk.is(c"FACE0000") {
                let (records, limit) = (chunk.records(file, &mut at, FACE, name)?, count(self.vertices.records));
                for r in records.iter() {
                    for k in 0..3 {
                        let vertex = r.le_short(2 * k) as u16 as i32;
                        if vertex >= limit {
                            super::xrs_modload_printf(c"%s: face->vtxwindex[%i] %i >= numvtxw %i\n".as_ptr(), name, k as c_int, vertex, limit);
                        }
                    }
                }
                self.faces = Indexed { records: Some(records), limit, limit2: 0 };
            } else if chunk.is(c"MATT0000") {
                self.materials = Some(chunk.records(file, &mut at, MATERIAL, name)?);
            } else if chunk.is(c"REFSKELT") {
                let records = chunk.records(file, &mut at, BONE, name)?;
                let limit = chunk.count();
                for r in records.iter() {
                    let parent = r.le(72);
                    if parent < 0 || parent >= limit {
                        super::xrs_modload_printf(c"%s: bone->parent %i >= numbones %i\n".as_ptr(), name, parent, limit);
                    }
                }
                self.bones = Some(records);
            } else if chunk.is(c"RAWWEIGHTS") {
                let records = chunk.records(file, &mut at, WEIGHT, name)?;
                let (limit, limit2) = (count(self.points), count(self.bones));
                for r in records.iter() {
                    let (point, bone) = (r.le(4), r.le(8));
                    if point < 0 || point >= limit {
                        super::xrs_modload_printf(c"%s: weight->pntsindex %i >= numpnts %i\n".as_ptr(), name, point, limit);
                    }
                    if bone < 0 || bone >= limit2 {
                        super::xrs_modload_printf(c"%s: weight->boneindex %i >= numbones %i\n".as_ptr(), name, bone, limit2);
                    }
                }
                self.weights = Indexed { records: Some(records), limit, limit2 };
            }
            // (other chunks are not skipped: what is in them is read as chunk headers, as in the C)
        }
        Some(last)
    }

    /// The animations. Returns the last chunk's name if there is one.
    unsafe fn read_anims(&mut self, file: File<'a>, m: *const model_s, animname: *const c_char) -> Option<Option<*const c_char>> {
        let numbones = count(self.bones);
        let mut last = None;
        let mut at = 0;
        while let Some(chunk) = Chunk::next(file, &mut at, animname) {
            last = Some(chunk.id());
            if chunk.is(c"ANIMHEAD") {
                // nothing to do
            } else if chunk.is(c"BONENAMES") {
                if chunk.count() != numbones && chunk.r.le(24) == BONE as i32 {
                    super::xrs_modload_error(c"%s: this loader only supports animations with the same bones as the mesh".as_ptr(), name(m));
                }
                let records = chunk.records(file, &mut at, BONE, animname)?;
                for (r, bone) in records.iter().zip(self.bones.iter().flat_map(|b| b.iter())) {
                    let parent = r.le(72);
                    if parent < 0 || parent >= numbones {
                        super::xrs_modload_printf(c"%s: bone->parent %i >= numanimbones %i\n".as_ptr(), animname, parent, numbones);
                    }
                    let same = CStr::from_ptr(r.ptr(0)) == CStr::from_ptr(bone.ptr(0));
                    if !same || below(parent, numbones) != below(bone.le(72), numbones) {
                        super::xrs_modload_error(c"%s: this loader only supports animations with the same bones as the mesh".as_ptr(), animname);
                    }
                }
            } else if chunk.is(c"ANIMINFO") {
                let records = chunk.records(file, &mut at, ANIM, animname)?;
                for r in records.iter() {
                    if r.le(128) != numbones {
                        super::xrs_modload_printf(c"%s: animinfo->numbones != numbones, trying to load anyway!\n".as_ptr(), animname);
                    }
                }
                self.anims = Some(records);
            } else if chunk.is(c"ANIMKEYS") {
                self.keys = Some(chunk.records(file, &mut at, KEY, animname)?);
            } else {
                super::xrs_modload_printf(c"%s: unknown chunk ID \"%s\"\n".as_ptr(), animname, chunk.id());
            }
        }
        Some(last)
    }
}

unsafe fn load(m: *mut model_s, file: File, animfile: Option<File>, animname: *const c_char, areaweighting: bool) -> Loaded {
    let mut c = Contents::default();
    let mut lastchunk = c.read_model(file, m)?;
    if let Some(animfile) = animfile {
        lastchunk = c.read_anims(animfile, m, animname)?.unwrap_or(lastchunk);
    }
    let some = |r: Option<Records<'_>>| r.is_some_and(|r| !r.bytes().is_empty());
    if ![c.points, c.vertices.records, c.faces.records, c.materials, c.bones, c.weights.records].into_iter().all(some) {
        super::xrs_modload_error(c"%s: missing required chunks".as_ptr(), name(m));
    }
    let (points, vertices, faces) = (c.points?, c.vertices.records?, c.faces.records?);
    let (materials, bones, weights) = (c.materials?, c.bones?, c.weights.records?);
    let (numbones, nummaterials) = (count(c.bones), count(c.materials));

    // a repeated chunk can have fewer records than the one that indices were checked against
    let numpoints = count(c.points);
    if vertices.iter().any(|r| c.vertex_point(r) >= numpoints)
        || weights.iter().any(|r| c.weight_indices(r).1 >= numbones)
        || faces.iter().any(|r| r.0[6] as i32 >= nummaterials)
    {
        return None;
    }

    let anims = c.anims.filter(|a| !a.bytes().is_empty());
    if let Some(anims) = anims {
        let mut frames = 0i32;
        for r in anims.iter() {
            let n = r.le(164);
            frames = (n >= 0).then(|| frames.checked_add(n))??;
        }
        (*m).numframes = frames;
        if product(numbones, frames) != Some(count(c.keys)) {
            super::xrs_modload_error(c"%s: %s has incorrect number of animation keys".as_ptr(), animname, lastchunk);
        }
        // (the C loads a model without frames, and crashes when it is used)
        if frames == 0 {
            return None;
        }
    } else {
        (*m).numframes = 1;
    }

    let skinfiles = super::load_skinfiles(m);
    (*m).num_bones = numbones;
    (*m).num_poses = (*m).numframes;
    (*m).num_surfaces = nummaterials;
    allocate(m, count(c.vertices.records), count(c.faces.records))?;
    super::skin_scenes(m);

    let s = &raw mut (*m).surfmesh;
    for (i, r) in materials.iter().enumerate() {
        let texture = (*m).data_textures.add(i);
        let surface = (*m).data_surfaces.add(i);
        // psk models have no named sections: the shader's name is the section's name
        super::xrs_modload_buildskins(texture, skinfiles, r.ptr(0), r.ptr(0));
        *(*m).modelsurfaces_sorted.add(i) = i as c_int;
        (*surface).texture = texture;
        (*surface).num_firstvertex = 0;
        (*surface).num_vertices = (*s).num_vertices;
    }
    for (i, r) in vertices.iter().enumerate() {
        *((*s).data_vertex3f as *mut [f32; 3]).add(i) = points.at(c.vertex_point(r) as usize).le_floats(0);
        *((*s).data_texcoordtexture2f as *mut [f32; 2]).add(i) = r.le_floats(4);
    }
    sort_faces(m, faces, c.faces.limit);
    load_bones(m, bones);
    mesh::base_poses(m, |i| {
        let r = bones.at(i);
        from_origin_quat(r.le_floats(92), quat(r, 76, i == 0))
    });
    load_weights(m, &c, vertices, weights, numpoints as usize);
    shrink(m);
    if let Some(anims) = anims {
        load_scenes(m, anims);
        let root = |i: usize| i % numbones as usize == 0;
        load_poses(m, c.keys, |r, i| (r.le_floats(0), quat(r, 12, root(i))));
    } else {
        let scene = (*m).animscenes;
        super::xrs_modload_strlcpy(&raw mut (*scene).name as *mut c_char, c"base".as_ptr(), 32, FUNCTION.as_ptr());
        super::single_scene(scene, 0);
        load_poses(m, c.bones, |r, i| (r.le_floats(92), quat(r, 76, i == 0)));
    }
    super::xrs_modload_freeskinfiles(skinfiles);
    super::xrs_modload_sortsurfaces();

    mesh::copy_elements(m);
    super::xrs_modload_validateelements((*s).data_element3i, (*s).data_element3s, (*s).num_triangles, 0, (*s).num_vertices);
    mesh::build_normals(m, areaweighting);
    mesh::finish_skeletal(m, areaweighting)
}

unsafe fn allocate(m: *mut model_s, vertices: i32, triangles: i32) -> Option<()> {
    super::count_surfaces(m)?;
    let s = &raw mut (*m).surfmesh;
    (*s).num_vertices = vertices;
    (*s).num_triangles = triangles;
    (*s).num_blends = 0;
    let bones = (*m).num_bones;
    let poses = product((*m).num_poses, bones)?;
    let mut data = Pieces(super::alloc(skeletal_size((*m).num_surfaces, triangles, vertices, poses, bones)?));
    take_skeletal(m, &mut data, poses);
    (*m).data_surfaces = super::alloc_type((*m).num_surfaces)?;
    (*m).data_textures = super::alloc_type((*m).num_textures)?;
    (*m).skinscenes = super::alloc_type((*m).numskins)?;
    (*m).data_bones = super::alloc_type(bones)?;
    (*m).animscenes = super::alloc_type((*m).numframes)?;
    (*s).data_blendweights = super::alloc_type(vertices)?;
    Some(())
}

/// the faces, grouped into surfaces by material
unsafe fn sort_faces(m: *mut model_s, faces: Records, limit: i32) {
    let surface = |r: Record| (*m).data_surfaces.add(r.0[6] as usize);
    for r in faces.iter() {
        (*surface(r)).num_triangles += 1;
    }
    let mut first = 0;
    for i in 0..(*m).num_surfaces as usize {
        let s = (*m).data_surfaces.add(i);
        (*s).num_firsttriangle = first;
        first += (*s).num_triangles;
        (*s).num_triangles = 0;
    }
    let out = (*m).surfmesh.data_element3i as *mut [i32; 3];
    for r in faces.iter() {
        let s = surface(r);
        *out.add(((*s).num_firsttriangle + (*s).num_triangles) as usize) = Contents::face(r, limit);
        (*s).num_triangles += 1;
    }
}

unsafe fn load_bones(m: *mut model_s, bones: Records) {
    let numbones = (*m).num_bones;
    for (i, r) in bones.iter().enumerate() {
        let bone = (*m).data_bones.add(i);
        super::xrs_modload_strlcpy(&raw mut (*bone).name as *mut c_char, r.ptr(0), 64, FUNCTION.as_ptr());
        let parent = below(r.le(72), numbones);
        // the root has itself as parent
        (*bone).parent = if i > 0 || parent > 0 { parent } else { -1 };
        if (*bone).parent >= i as i32 {
            super::xrs_modload_error(c"%s bone[%i].parent >= %i".as_ptr(), name(m), i as i32, i as i32);
        }
    }
}

/// The strongest four weights of every vertex. The file has them by point, in any order; the C goes through all of
/// them for every vertex, this sorts them by point first (keeping the order, which decides between equal ones).
unsafe fn load_weights(m: *mut model_s, c: &Contents, vertices: Records, weights: Records, numpoints: usize) {
    let mut points = vec![Weights::default(); numpoints];
    for r in weights.iter() {
        let (point, bone) = c.weight_indices(r);
        let [influence] = r.le_floats(0);
        // (no vertex refers to a point that a later chunk took away)
        if let Some(w) = points.get_mut(point as usize) {
            w.insert(bone, influence);
        }
    }
    let mut blends = Blends::begin(m);
    for (i, r) in vertices.iter().enumerate() {
        blends.set_vertex(i, &points[c.vertex_point(r) as usize]);
    }
    blends.end();
}

/// one scene per frame, named after the animation it is in
unsafe fn load_scenes(m: *mut model_s, anims: Records) {
    let mut i = 0;
    for r in anims.iter() {
        let name = CStr::from_ptr(r.ptr(0)).to_bytes();
        let [fps] = r.le_floats(152);
        for j in 0..r.le(164) {
            let scene = (*m).animscenes.add(i as usize);
            // "%s_%d", cut to fit
            let mut digits = [0u8; 10];
            let mut start = digits.len();
            let mut n = j;
            loop {
                start -= 1;
                digits[start] = b'0' + (n % 10) as u8;
                n /= 10;
                if n == 0 {
                    break;
                }
            }
            let text = name.iter().chain(b"_").chain(&digits[start..]);
            for (o, &b) in (*(&raw mut (*scene).name)).iter_mut().take(31).zip(text) {
                *o = b as c_char;
            }
            super::single_scene(scene, i);
            (*scene).framerate = fps;
            i += 1;
        }
    }
}

/// poses from records that `read` gives the origin and quaternion of
unsafe fn load_poses(m: *mut model_s, records: Option<Records>, read: impl Fn(Record, usize) -> ([f32; 3], [f32; 4])) {
    let mut biggest = 0.0f32;
    let records = || records.iter().flat_map(|r| r.iter()).enumerate();
    for (i, r) in records() {
        for v in read(r, i).0 {
            biggest = cmax(biggest, v.abs());
        }
    }
    mesh::set_posescale(m, biggest, true);
    let out = (*m).data_poses7s as *mut [i16; 7];
    for (i, r) in records() {
        let (origin, q) = read(r, i);
        *out.add(i) = pose7s(origin, (*m).num_poseinvscale, canonical_quat(q));
    }
}

/// Mod_PSKMODEL_Load from after its header check to the collision tree. `anim` is the PSA file, or null.
///
/// # Safety
/// as xrs_modload_iqm, for both files; the model has its functions and type set
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_psk(
    m: *mut model_s,
    buffer: *const u8,
    bufferend: *const u8,
    anim: *const u8,
    animend: *const u8,
    animname: *const c_char,
    areaweighting: bool,
) -> bool {
    let animfile = if anim.is_null() { None } else { File::new(anim, animend) };
    let loaded = match File::new(buffer, bufferend) {
        Some(file) => load(m, file, animfile, animname, areaweighting),
        None => None,
    };
    super::finish(m, loaded)
}
