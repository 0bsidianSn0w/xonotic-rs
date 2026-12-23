// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/model_iqm.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Inter-Quake Models (version 1 and 2): Mod_INTERQUAKEMODEL_Load.

use super::blend::Blends;
use super::file::{copy_floats, File, Record, Records};
use super::matrix::{canonical_quat, concat, extend, from_doom3_joint, invert_simple, rows, M34};
use super::mesh::{self, pose7s};
use super::{cmax, name, slice_mut, total, Loaded, Pieces};
use crate::sys::{blendweights_s, model_s, modtype_t, synctype_t};
use core::ffi::{c_char, CStr};

const FUNCTION: &CStr = c"Mod_INTERQUAKEMODEL_Load";
const HEADER: usize = 124;

/// iqmheader_t after its id and version, up to the comment
struct Header {
    num_text: u32,
    ofs_text: u32,
    num_meshes: u32,
    ofs_meshes: u32,
    num_vertexarrays: u32,
    num_vertexes: u32,
    ofs_vertexarrays: u32,
    num_triangles: u32,
    ofs_triangles: u32,
    ofs_neighbors: u32,
    num_joints: u32,
    ofs_joints: u32,
    num_poses: u32,
    ofs_poses: u32,
    num_anims: u32,
    ofs_anims: u32,
    num_frames: u32,
    num_framechannels: u32,
    ofs_frames: u32,
    ofs_bounds: u32,
    num_comment: u32,
    ofs_comment: u32,
}

impl Header {
    fn read(h: Record) -> Header {
        let f = |offset| h.le_u32(offset);
        Header {
            num_text: f(28),
            ofs_text: f(32),
            num_meshes: f(36),
            ofs_meshes: f(40),
            num_vertexarrays: f(44),
            num_vertexes: f(48),
            ofs_vertexarrays: f(52),
            num_triangles: f(56),
            ofs_triangles: f(60),
            ofs_neighbors: f(64),
            num_joints: f(68),
            ofs_joints: f(72),
            num_poses: f(76),
            ofs_poses: f(80),
            num_anims: f(84),
            ofs_anims: f(88),
            num_frames: f(92),
            num_framechannels: f(96),
            ofs_frames: f(100),
            ofs_bounds: f(104),
            num_comment: f(108),
            ofs_comment: f(112),
        }
    }
}

/// the arrays of a file, all inside it
struct Contents<'a> {
    file: File<'a>,
    version1: bool,
    h: Header,
    joints: Records<'a>,
    poses: Records<'a>,
    anims: Records<'a>,
    meshes: Records<'a>,
    vertexarrays: Records<'a>,
    triangles: Records<'a>,
    /// from `ofs_frames` to the end of the file: how much of it frames use is up to the channel masks
    frames: Records<'a>,
    bounds: Option<Records<'a>>,
}

impl<'a> Contents<'a> {
    fn new(file: File<'a>, version1: bool, h: Header) -> Option<Contents<'a>> {
        let array = |offset: u32, count: u32, size: usize| file.records(offset, count, size);
        array(h.ofs_text, h.num_text, 1)?;
        array(h.ofs_comment, h.num_comment, 1)?;
        if h.ofs_neighbors != 0 {
            array(h.ofs_neighbors, h.num_triangles, 12)?;
        }
        // (the product wraps in the C, the masks tell what is really there: see `is_sound`)
        array(h.ofs_frames, h.num_frames.wrapping_mul(h.num_framechannels), 2)?;
        Some(Contents {
            joints: array(h.ofs_joints, h.num_joints, if version1 { 44 } else { 48 })?,
            poses: array(h.ofs_poses, h.num_poses, if version1 { 80 } else { 88 })?,
            anims: array(h.ofs_anims, h.num_anims, 20)?,
            meshes: array(h.ofs_meshes, h.num_meshes, 24)?,
            vertexarrays: array(h.ofs_vertexarrays, h.num_vertexarrays, 20)?,
            triangles: array(h.ofs_triangles, h.num_triangles, 12)?,
            frames: file.records(h.ofs_frames, file.len() - h.ofs_frames as usize, 1)?,
            bounds: if h.ofs_bounds != 0 { Some(array(h.ofs_bounds, h.num_frames, 32)?) } else { None },
            file,
            version1,
            h,
        })
    }

    /// Whether what the arrays refer to is there, which the C takes for granted: the channels of all frames, no
    /// more poses than the model has bones, names, and the vertices and triangles of the meshes.
    fn is_sound(&self) -> bool {
        let h = &self.h;
        let channels: u64 = self.pose_iter().map(|p| p.channels() as u64).sum();
        let within = |r: Record, offset: usize, count: u32| r.le_u32(offset + 4) == 0 || r.le_u32(offset) as u64 + r.le_u32(offset + 4) as u64 <= count as u64;
        i32::try_from(h.num_frames).is_ok()
            && channels.checked_mul(2 * h.num_frames as u64).is_some_and(|n| n <= self.frames.bytes().len() as u64)
            && (h.num_frames == 0 || h.num_poses <= h.num_joints)
            && (h.num_triangles == 0 || h.num_vertexes > 0)
            && self.joints.iter().chain(self.anims.iter()).all(|r| self.text(r.le_u32(0)).is_some())
            && self.meshes.iter().all(|r| {
                self.text(r.le_u32(0)).is_some() && self.text(r.le_u32(4)).is_some() && within(r, 8, h.num_vertexes) && within(r, 16, h.num_triangles)
            })
    }

    fn text(&self, offset: u32) -> Option<*const c_char> {
        if self.h.num_text != 0 && self.h.ofs_text != 0 {
            self.file.text(self.h.ofs_text as u64 + offset as u64)
        } else {
            (offset == 0).then_some(c"".as_ptr())
        }
    }

    fn pose_iter(&self) -> impl Iterator<Item = Pose> + use<'a> {
        let v1 = self.version1;
        self.poses.iter().map(move |r| Pose::read(r, v1))
    }
}

/// How the channels of one bone are stored in the frames: translation, rotation (3 in version 1, else 4) and scale
/// (not used). A channel is its offset, plus its scale times a short from the frame if it is in the mask.
struct Pose {
    mask: u32,
    offset: [f32; 7],
    scale: [f32; 7],
}

impl Pose {
    fn read(r: Record, version1: bool) -> Pose {
        let (mask, scales) = if version1 { (0x1ff, 44) } else { (0x3ff, 48) };
        Pose { mask: r.le_u32(4) & mask, offset: r.le_floats(8), scale: r.le_floats(scales) }
    }

    /// shorts per frame
    fn channels(&self) -> u32 {
        self.mask.count_ones()
    }

    /// the first `count` channels of the next frame, and past the rest
    #[inline(always)]
    fn next(&self, count: usize, data: &mut &[u8]) -> [f32; 7] {
        let mut v = self.offset;
        let mut pos = 0;
        for (i, v) in v.iter_mut().enumerate().take(count) {
            *v += if self.mask & 1 << i != 0 {
                pos += 2;
                u16::from_le_bytes([data[pos - 2], data[pos - 1]]) as f32 * self.scale[i]
            } else {
                0.0
            };
        }
        *data = &data[2 * self.channels() as usize..];
        v
    }
}

/// the w of a quaternion in version 1, which only stores the rest
#[inline(always)]
fn missing_w(q: [f32; 3]) -> [f32; 4] {
    let w = 1.0 - (q[0] * q[0] + q[1] * q[1] + q[2] * q[2]);
    [q[0], q[1], q[2], if w > 0.0 { -(w as f64).sqrt() as f32 } else { 0.0 }]
}

/// a joint's translation and rotation
fn joint(r: Record, version1: bool) -> ([f32; 3], [f32; 4]) {
    (r.le_floats(8), if version1 { missing_w(r.le_floats(20)) } else { canonical_quat(r.le_floats(20)) })
}

/// the vertex arrays that are usable: of the right format and inside the file
#[derive(Default)]
struct VertexArrays<'a> {
    position: Option<Records<'a>>,
    texcoord: Option<Records<'a>>,
    normal: Option<Records<'a>>,
    tangent: Option<Records<'a>>,
    /// indices and weights
    blendindexes: Option<Records<'a>>,
    blendweights: Option<Records<'a>>,
    color4f: Option<Records<'a>>,
    color4ub: Option<Records<'a>>,
}

impl<'a> VertexArrays<'a> {
    fn find(c: &Contents<'a>) -> VertexArrays<'a> {
        const UBYTE: i32 = 1;
        const FLOAT: i32 = 7;
        let mut v = VertexArrays::default();
        for r in c.vertexarrays.iter() {
            let (format, size) = (r.le(8), r.le(12));
            let slot = match (r.le(0), format, size) {
                (0, FLOAT, 3) => &mut v.position,
                (1, FLOAT, 2) => &mut v.texcoord,
                (2, FLOAT, 3) => &mut v.normal,
                (3, FLOAT, 4) => &mut v.tangent,
                (4, UBYTE, 4) => &mut v.blendindexes,
                (5, UBYTE, 4) => &mut v.blendweights,
                (6, FLOAT, 4) => &mut v.color4f,
                (6, UBYTE, 4) => &mut v.color4ub,
                _ => continue,
            };
            let bytes = size as usize * if format == FLOAT { 4 } else { 1 };
            if let Some(array) = c.file.records(r.le_u32(16), c.h.num_vertexes, bytes) {
                *slot = Some(array);
            }
        }
        v
    }

    fn blends(&self) -> Option<(Records<'a>, Records<'a>)> {
        Some((self.blendindexes?, self.blendweights?))
    }
}

unsafe fn load(m: *mut model_s, file: File, areaweighting: bool) -> Loaded {
    let Some(header) = file.record(0usize, HEADER) else {
        super::xrs_modload_error(c"Mod_INTERQUAKEMODEL_Load: %s is not an Inter-Quake Model %d".as_ptr(), name(m), file.len() as i32);
    };
    if &header.0[..16] != b"INTERQUAKEMODEL\0" {
        super::xrs_modload_error(c"Mod_INTERQUAKEMODEL_Load: %s is not an Inter-Quake Model".as_ptr(), name(m));
    }
    let version = header.le(16);
    if version != 1 && version != 2 {
        super::xrs_modload_error(c"Mod_INTERQUAKEMODEL_Load: only version 1 and 2 models are currently supported (name = %s)".as_ptr(), name(m));
    }
    (*m).modeldatatypestring = c"IQM".as_ptr();
    (*m).type_ = modtype_t::mod_alias;
    (*m).synctype = synctype_t::ST_RAND;

    let Some(c) = Contents::new(file, version == 1, Header::read(header)) else {
        super::xrs_modload_printf(c"%s has invalid size or offset information\n".as_ptr(), name(m));
        return Some(false);
    };
    let h = &c.h;
    let arrays = VertexArrays::find(&c);
    let blends = arrays.blends();
    if h.num_vertexes > 0 && (arrays.position.is_none() || arrays.texcoord.is_none() || ((h.num_frames > 0 || h.num_anims > 0) && blends.is_none())) {
        super::xrs_modload_printf(c"%s is missing vertex array data\n".as_ptr(), name(m));
        return Some(false);
    }
    // (joints alone make the C use the blends too, and crash)
    if h.num_vertexes > 0 && h.num_joints > 0 && blends.is_none() {
        super::xrs_modload_printf(c"%s is missing vertex array data (blends)\n".as_ptr(), name(m));
        return Some(false);
    }
    if !c.is_sound() {
        super::xrs_modload_printf(c"%s has invalid size or offset information (data out of bounds)\n".as_ptr(), name(m));
        return Some(false);
    }

    super::xrs_modload_setfunctions(super::ANIMATE_SKELETAL);
    let skinfiles = super::load_skinfiles(m);
    let hascolors = arrays.color4f.is_some() || arrays.color4ub.is_some();
    allocate(m, h, hascolors, blends.is_some())?;
    super::skin_scenes(m);

    let mesh = &raw mut (*m).surfmesh;
    load_joints(m, &c);
    load_anims(m, &c);
    (*mesh).isanimated = (*m).num_bones > 1 || (*m).numframes > 1 || (*(*m).animscenes).framecount > 1;
    load_poses(m, &c);
    if let Some(bounds) = c.bounds {
        load_bounds(m, bounds);
    }

    for (o, w) in slice_mut((*mesh).data_element3i, (*mesh).num_triangles * 3).iter_mut().zip(c.triangles.words()) {
        *o = i32::from_le_bytes(w);
    }
    mesh::copy_elements(m);
    super::xrs_modload_validateelements((*mesh).data_element3i, (*mesh).data_element3s, (*mesh).num_triangles, 0, (*mesh).num_vertices);
    load_vertices(m, &arrays);
    if let Some((indexes, weights)) = blends {
        load_blends(m, indexes, weights);
    }

    for (i, r) in c.meshes.iter().enumerate() {
        *(*m).modelsurfaces_sorted.add(i) = i as i32;
        let texture = (*m).data_textures.add(i);
        let surface = (*m).data_surfaces.add(i);
        (*surface).texture = texture;
        (*surface).num_firsttriangle = r.le(16);
        (*surface).num_triangles = r.le(20);
        (*surface).num_firstvertex = r.le(8);
        (*surface).num_vertices = r.le(12);
        super::xrs_modload_buildskins(texture, skinfiles, c.text(r.le_u32(0))?, c.text(r.le_u32(4))?);
    }
    super::xrs_modload_freeskinfiles(skinfiles);
    super::xrs_modload_sortsurfaces();

    // everything that is not in the file
    if arrays.normal.is_none() {
        mesh::build_normals(m, areaweighting);
    }
    if arrays.normal.is_none() || arrays.tangent.is_none() {
        mesh::build_texture_vectors(m, areaweighting);
    }
    if c.bounds.is_none() {
        mesh::calculate_bounding_box(m);
    }
    Some(true)
}

/// the counts and all memory of the model
unsafe fn allocate(m: *mut model_s, h: &Header, hascolors: bool, hasblends: bool) -> Option<()> {
    let int = |v: u32| i32::try_from(v).ok();
    let mesh = &raw mut (*m).surfmesh;
    (*m).numframes = int(h.num_anims.max(1))?;
    (*m).num_bones = int(h.num_joints)?;
    (*m).num_poses = int(h.num_frames.max(1))?;
    (*m).num_surfaces = int(h.num_meshes)?;
    super::count_surfaces(m)?;
    (*mesh).num_vertices = int(h.num_vertexes)?;
    (*mesh).num_triangles = int(h.num_triangles)?;
    let (vertices, triangles, bones) = ((*mesh).num_vertices, (*mesh).num_triangles, (*m).num_bones);
    let poses = super::product((*m).num_poses, bones)?;
    let colors = if hascolors { vertices } else { 0 };
    let shorts = if vertices <= 65536 { triangles } else { 0 };
    let blended = if hasblends { vertices } else { 0 };
    let size = total(&[(vertices, 56), (colors, 16), (bones, 48), ((*m).num_surfaces, 4), (triangles, 12), (shorts, 6), (poses, 14), (blended, 2 + 8)])?;

    // in descending order of alignment
    let mut data = Pieces(super::alloc(size));
    (*mesh).data_vertex3f = data.take(vertices * 3);
    (*mesh).data_svector3f = data.take(vertices * 3);
    (*mesh).data_tvector3f = data.take(vertices * 3);
    (*mesh).data_normal3f = data.take(vertices * 3);
    (*mesh).data_texcoordtexture2f = data.take(vertices * 2);
    if hascolors {
        (*mesh).data_lightmapcolor4f = data.take(vertices * 4);
    }
    (*m).data_baseboneposeinverse = data.take(bones * 12);
    (*m).modelsurfaces_sorted = data.take((*m).num_surfaces);
    (*mesh).data_element3i = data.take(triangles * 3);
    (*m).data_poses7s = data.take(poses * 7);
    if vertices <= 65536 {
        (*mesh).data_element3s = data.take(triangles * 3);
    }
    if hasblends {
        (*mesh).num_blends = 0;
        (*mesh).blends = data.take(vertices);
        (*mesh).data_skeletalindex4ub = data.take(vertices * 4);
        (*mesh).data_skeletalweight4ub = data.take(vertices * 4);
    }
    (*m).data_surfaces = super::alloc_type((*m).num_surfaces)?;
    (*m).data_textures = super::alloc_type((*m).num_textures)?;
    (*m).skinscenes = super::alloc_type((*m).numskins)?;
    (*m).data_bones = super::alloc_type(bones)?;
    (*m).animscenes = super::alloc_type((*m).numframes)?;
    if hasblends {
        (*mesh).data_blendweights = super::alloc_type(vertices)?;
    }
    Some(())
}

/// the bones, and the inverses of their matrices in the base pose
unsafe fn load_joints(m: *mut model_s, c: &Contents) {
    let inverse = (*m).data_baseboneposeinverse as *mut M34;
    for (i, r) in c.joints.iter().enumerate() {
        let bone = (*m).data_bones.add(i);
        copy_name(&raw mut (*bone).name, c, r);
        let parent = r.le(4);
        (*bone).parent = parent;
        if parent >= i as i32 {
            super::xrs_modload_error(c"%s bone[%i].parent >= %i".as_ptr(), name(m), i as i32, i as i32);
        }
        let (origin, q) = joint(r, c.version1);
        let mut inv = invert_simple(&from_doom3_joint(origin, [q[0], q[1], q[2]]));
        if parent >= 0 {
            inv = concat(&inv, &extend(&*inverse.add(parent as usize)));
        }
        *inverse.add(i) = rows(&inv);
    }
}

/// the name at the start of `r`, cut to the length of `dst`
unsafe fn copy_name<const N: usize>(dst: *mut [c_char; N], c: &Contents, r: Record) {
    if let Some(text) = c.text(r.le_u32(0)) {
        super::xrs_modload_strlcpy(dst as *mut c_char, text, N, FUNCTION.as_ptr());
    }
}

unsafe fn load_anims(m: *mut model_s, c: &Contents) {
    for (i, r) in c.anims.iter().enumerate() {
        let scene = (*m).animscenes.add(i);
        copy_name(&raw mut (*scene).name, c, r);
        (*scene).firstframe = r.le(4);
        (*scene).framecount = r.le(8);
        (*scene).loop_ = r.le(16) & 1;
        [(*scene).framerate] = r.le_floats(12);
    }
    if c.h.num_anims == 0 {
        let scene = (*m).animscenes;
        super::xrs_modload_strlcpy(&raw mut (*scene).name as *mut c_char, c"static".as_ptr(), 32, FUNCTION.as_ptr());
        super::single_scene(scene, 0);
    }
}

/// all frames as poses of 7 shorts, or the joints as the only one
unsafe fn load_poses(m: *mut model_s, c: &Contents) {
    let poses: Vec<Pose> = c.pose_iter().collect();
    let noframes = c.h.num_frames == 0;
    let mut biggest = 0.0f32;
    for p in &poses {
        for i in 0..3 {
            biggest = cmax(biggest, p.offset[i].abs());
        }
        for i in 0..3 {
            biggest = cmax(biggest, (p.offset[i] + 65535.0 * p.scale[i]).abs());
        }
    }
    if noframes {
        for r in c.joints.iter() {
            for v in joint(r, c.version1).0 {
                biggest = cmax(biggest, v.abs());
            }
        }
    }
    mesh::set_posescale(m, biggest, false);
    let invscale = (*m).num_poseinvscale;
    let out = slice_mut((*m).data_poses7s as *mut [i16; 7], (*m).num_poses * (*m).num_bones);
    if noframes {
        for (o, r) in out.iter_mut().zip(c.joints.iter()) {
            let (origin, q) = joint(r, c.version1);
            *o = pose7s(origin, invscale, q);
        }
        return;
    }
    let mut data = c.frames.bytes();
    if poses.is_empty() {
        return;
    }
    // frame after frame, without a gap even if the model has more bones than the frames
    for frame in out.chunks_exact_mut(poses.len()).take(c.h.num_frames as usize) {
        for (o, p) in frame.iter_mut().zip(&poses) {
            *o = if c.version1 {
                let v = p.next(6, &mut data);
                pose7s([v[0], v[1], v[2]], invscale, missing_w([v[3], v[4], v[5]]))
            } else {
                let v = p.next(7, &mut data);
                pose7s([v[0], v[1], v[2]], invscale, canonical_quat([v[3], v[4], v[5], v[6]]))
            };
        }
    }
}

/// the boxes around all frames, from the box of each
unsafe fn load_bounds(m: *mut model_s, bounds: Records) {
    let (mut mins, mut maxs, mut xyradius, mut radius) = ([0.0f32; 3], [0.0f32; 3], 0.0f32, 0.0f32);
    for (i, r) in bounds.iter().enumerate() {
        let (lo, hi, [xy, all]) = (r.le_floats::<3>(0), r.le_floats::<3>(12), r.le_floats(24));
        if i == 0 {
            (mins, maxs) = (lo, hi);
        }
        for k in 0..3 {
            if mins[k] > lo[k] {
                mins[k] = lo[k];
            }
            if maxs[k] < hi[k] {
                maxs[k] = hi[k];
            }
        }
        if xy > xyradius {
            xyradius = xy;
        }
        if all > radius {
            radius = all;
        }
    }
    mesh::set_bounds(m, mins, maxs, xyradius, radius);
}

unsafe fn load_vertices(m: *mut model_s, arrays: &VertexArrays) {
    let mesh = &raw mut (*m).surfmesh;
    let n = (*mesh).num_vertices;
    if let Some(position) = arrays.position {
        copy_floats(position, slice_mut((*mesh).data_vertex3f, n * 3));
    }
    if let Some(texcoord) = arrays.texcoord {
        copy_floats(texcoord, slice_mut((*mesh).data_texcoordtexture2f, n * 2));
    }
    if let Some(normal) = arrays.normal {
        copy_floats(normal, slice_mut((*mesh).data_normal3f, n * 3));
        if let Some(tangent) = arrays.tangent {
            let normals = slice_mut((*mesh).data_normal3f as *mut [f32; 3], n);
            let svectors = slice_mut((*mesh).data_svector3f as *mut [f32; 3], n);
            let tvectors = slice_mut((*mesh).data_tvector3f as *mut [f32; 3], n);
            let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
            for (((r, n), s), t) in tangent.iter().zip(normals).zip(svectors).zip(tvectors) {
                let [x, y, z, w] = r.le_floats(0);
                *s = [x, y, z];
                *t = if w < 0.0 { cross(*s, *n) } else { cross(*n, *s) };
            }
        }
    }
    if let Some(color) = arrays.color4f {
        copy_floats(color, slice_mut((*mesh).data_lightmapcolor4f, n * 4));
    } else if let Some(color) = arrays.color4ub {
        for (o, &c) in slice_mut((*mesh).data_lightmapcolor4f, n * 4).iter_mut().zip(color.bytes()) {
            *o = c as f32 * (1.0 / 255.0);
        }
    }
}

/// the bones and weights of every vertex
unsafe fn load_blends(m: *mut model_s, indexes: Records, weights: Records) {
    let mesh = &raw mut (*m).surfmesh;
    let n = (*mesh).num_vertices;
    slice_mut((*mesh).data_skeletalindex4ub, n * 4).copy_from_slice(indexes.bytes());
    slice_mut((*mesh).data_skeletalweight4ub, n * 4).copy_from_slice(weights.bytes());
    let mut blends = Blends::begin(m);
    for ((o, index), influence) in slice_mut((*mesh).blends, n).iter_mut().zip(indexes.words()).zip(weights.words()) {
        *o = blends.add(blendweights_s { index, influence });
    }
    blends.end();
}

/// Mod_INTERQUAKEMODEL_Load up to the collision tree. False if the model stays empty, with a message.
///
/// # Safety
/// `m` is `loadmodel`, freshly reset and with its memory pool; the file from `buffer` to `bufferend` is followed by
/// a 0 byte.
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_iqm(m: *mut model_s, buffer: *const u8, bufferend: *const u8, areaweighting: bool) -> bool {
    let loaded = match File::new(buffer, bufferend) {
        Some(file) => load(m, file, areaweighting),
        None => None,
    };
    super::finish(m, loaded)
}
