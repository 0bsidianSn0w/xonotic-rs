// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Vertex morphs: Mod_MD3_AnimateVertices and Mod_MDL_AnimateVertices. The C makes one pass over the vertices per
//! blended frame, adding to the output; here each vertex is summed over the frames in registers, in the same order.

use super::{v4::V4, MAX_FRAMEBLENDS};
use crate::sys::{frameblend_s, md3vertex_s, model_s, texvecvertex_s, trivertx_s};

extern "C" {
    /// sine of 256ths of a turn, 0..320 so that +64 gives the cosine (model_alias.c)
    static mod_md3_sin: [f32; 320];
    /// NUMVERTEXNORMALS directions (mathlib.c)
    static m_bytenormals: [[f32; 3]; 162];
}

const _: () = assert!(core::mem::size_of::<md3vertex_s>() == 8 && core::mem::size_of::<trivertx_s>() == 4 && core::mem::size_of::<texvecvertex_s>() == 6);

/// `num_vertices` vertices of one frame, and its weight
type Frame<T> = (*const T, f32);

/// Runs a pass with the number of frames known at compile time in the common cases (one frame, or lerping two).
macro_rules! pass {
    ($f:ident($frames:expr $(, $arg:expr)*)) => {
        match *$frames {
            [] => {}
            [a] => $f(&[a] $(, $arg)*),
            [a, b] => $f(&[a, b] $(, $arg)*),
            _ => $f($frames $(, $arg)*),
        }
    };
}

/// Writes `value(i)` for all `n` vertices, three floats each. Four are stored where the fourth belongs to the next
/// vertex, which replaces it.
#[inline(always)]
unsafe fn write(n: usize, out: *mut f32, value: impl Fn(usize) -> V4) {
    for i in 0..n - 1 {
        value(i).store(out.add(3 * i));
    }
    value(n - 1).store3(out.add(3 * (n - 1)));
}

/// The blended frames: all entries, and how many there are up to the last one with a weight above 0.
struct Blend {
    subframe: [usize; MAX_FRAMEBLENDS],
    lerp: [f32; MAX_FRAMEBLENDS],
    count: usize,
}

impl Blend {
    /// a frame outside 0..`num_frames` (the C reads out of bounds) becomes frame 0
    fn new(frameblend: &[frameblend_s; MAX_FRAMEBLENDS], num_frames: i32) -> Blend {
        Blend {
            subframe: frameblend.map(|f| if (0..num_frames).contains(&f.subframe) { f.subframe as usize } else { 0 }),
            lerp: frameblend.map(|f| f.lerp),
            count: frameblend.iter().rposition(|f| f.lerp > 0.0).map_or(0, |i| i + 1),
        }
    }

    /// the vertices of every frame in `verts` (`n` per frame) with its weight times `scale`
    unsafe fn frames<T>(&self, verts: *const T, n: usize, scale: f32) -> [Frame<T>; MAX_FRAMEBLENDS] {
        core::array::from_fn(|k| (verts.wrapping_add(n * self.subframe[k]), self.lerp[k] * scale))
    }
}

/// origins in 1/64 units
#[inline(always)]
unsafe fn md3_origins(frames: &[Frame<md3vertex_s>], n: usize, out: *mut f32) {
    write(n, out, |i| {
        // origin and the two angle bytes, whose lane is not used
        let term = |f: &Frame<md3vertex_s>| V4::load_i16(f.0.add(i) as *const i16) * V4::splat(f.1);
        frames[1..].iter().fold(term(&frames[0]), |sum, f| sum + term(f))
    })
}

/// normals from yaw and pitch in 256ths of a turn
#[inline(always)]
unsafe fn md3_normals(frames: &[Frame<md3vertex_s>], n: usize, out: *mut f32) {
    let sin = &*&raw const mod_md3_sin;
    write(n, out, |i| {
        let term = |f: &Frame<md3vertex_s>| {
            let v = &*f.0.add(i);
            let (yaw, pitch) = (v.yaw as usize, v.pitch as usize);
            // z has no yaw factor: times 1 changes nothing
            V4::new([sin[yaw + 64], sin[yaw], sin[pitch + 64], 0.0]) * V4::new([sin[pitch], sin[pitch], 1.0, 0.0]) * V4::splat(f.1)
        };
        frames[1..].iter().fold(term(&frames[0]), |sum, f| sum + term(f))
    })
}

/// texture vectors in 127ths
#[inline(always)]
unsafe fn texture_vectors(frames: &[Frame<texvecvertex_s>], n: usize, svector3f: *mut f32, tvector3f: *mut f32) {
    // two overlapping reads of four of the six bytes; lane 3 is not used
    let s = |f: &Frame<texvecvertex_s>, i: usize| V4::from_i8((f.0.add(i) as *const [i8; 4]).read()) * V4::splat(f.1);
    let t = |f: &Frame<texvecvertex_s>, i: usize| {
        let [_, x, y, z] = ((f.0.add(i) as *const i8).add(2) as *const [i8; 4]).read();
        V4::from_i8([x, y, z, 0]) * V4::splat(f.1)
    };
    write(n, svector3f, |i| frames[1..].iter().fold(s(&frames[0], i), |sum, f| sum + s(f, i)));
    write(n, tvector3f, |i| frames[1..].iter().fold(t(&frames[0], i), |sum, f| sum + t(f, i)));
}

/// The texture vectors both formats share. The C writes tvector3f whenever svector3f is given; without tvector3f
/// it would crash, here that writes nothing.
unsafe fn morph_texture_vectors(model: &model_s, blend: &Blend, n: usize, svector3f: *mut f32, tvector3f: *mut f32) {
    if !svector3f.is_null() && !tvector3f.is_null() {
        let frames = blend.frames(model.surfmesh.data_morphtexvecvertex as *const texvecvertex_s, n, 1.0 / 127.0);
        pass!(texture_vectors(&frames[..blend.count], n, svector3f, tvector3f));
    }
}

/// Mod_MD3_AnimateVertices: the animated vertex arrays that are not null. Writes nothing if no frame has a weight.
///
/// # Safety
/// `model` a loaded MD3 model, `frameblend` MAX_FRAMEBLENDS entries, outputs null or 3 floats per vertex, not
/// overlapping each other or the model's morph data.
#[no_mangle]
pub unsafe extern "C" fn xrs_anim_md3_vertices(model: *const model_s, frameblend: *const frameblend_s, vertex3f: *mut f32, normal3f: *mut f32, svector3f: *mut f32, tvector3f: *mut f32) {
    let model = &*model;
    let mesh = &model.surfmesh;
    if mesh.num_vertices <= 0 || mesh.num_morphframes <= 0 {
        return;
    }
    let n = mesh.num_vertices as usize;
    let blend = Blend::new(&*(frameblend as *const [frameblend_s; MAX_FRAMEBLENDS]), mesh.num_morphframes);
    if !vertex3f.is_null() {
        let frames = blend.frames(mesh.data_morphmd3vertex as *const md3vertex_s, n, 1.0 / 64.0);
        pass!(md3_origins(&frames[..blend.count], n, vertex3f));
    }
    if !normal3f.is_null() {
        let frames = blend.frames(mesh.data_morphmd3vertex as *const md3vertex_s, n, 1.0);
        pass!(md3_normals(&frames[..blend.count], n, normal3f));
    }
    morph_texture_vectors(model, &blend, n, svector3f, tvector3f);
}

/// byte positions through each frame's scale, on top of the blended translation
#[inline(always)]
unsafe fn mdl_origins(frames: &[(*const trivertx_s, V4)], n: usize, translate: V4, out: *mut f32) {
    write(n, out, |i| {
        // the position and the normal's index, whose lane is not used
        frames.iter().fold(translate, |sum, f| sum + V4::from_u8((f.0.add(i) as *const [u8; 4]).read()) * f.1)
    })
}

/// normals from the 162 directions of the quake formats
#[inline(always)]
unsafe fn mdl_normals(frames: &[Frame<trivertx_s>], n: usize, out: *mut f32) {
    let normals = &*&raw const m_bytenormals;
    for i in 0..n {
        // an index past the table gives no direction, as in ByteToNormal (the C reads past the table here)
        let term = |f: &Frame<trivertx_s>| normals.get((*f.0.add(i)).lightnormalindex as usize).unwrap_or(&[0.0; 3]).map(|v| v * f.1);
        let mut sum = term(&frames[0]);
        for f in &frames[1..] {
            let t = term(f);
            sum = [sum[0] + t[0], sum[1] + t[1], sum[2] + t[2]];
        }
        (out.add(3 * i) as *mut [f32; 3]).write(sum);
    }
}

/// Mod_MDL_AnimateVertices (MDL and MD2): the animated vertex arrays that are not null. Writes nothing if no frame
/// has a weight.
///
/// # Safety
/// `model` a loaded MDL or MD2 model, the rest as for `xrs_anim_md3_vertices`.
#[no_mangle]
pub unsafe extern "C" fn xrs_anim_mdl_vertices(model: *const model_s, frameblend: *const frameblend_s, vertex3f: *mut f32, normal3f: *mut f32, svector3f: *mut f32, tvector3f: *mut f32) {
    let model = &*model;
    let mesh = &model.surfmesh;
    if mesh.num_vertices <= 0 || mesh.num_morphframes <= 0 {
        return;
    }
    let n = mesh.num_vertices as usize;
    let blend = Blend::new(&*(frameblend as *const [frameblend_s; MAX_FRAMEBLENDS]), mesh.num_morphframes);
    let verts = mesh.data_morphmdlvertex as *const trivertx_s;
    if !vertex3f.is_null() {
        // MD2 has a scale and translation per frame, MDL one for all; lane 3 is not used
        let size = |k: usize| -> [[f32; 3]; 2] {
            if mesh.data_morphmd2framesize6f.is_null() {
                [mesh.num_morphmdlframescale, mesh.num_morphmdlframetranslate]
            } else {
                (mesh.data_morphmd2framesize6f.add(6 * blend.subframe[k]) as *const [[f32; 3]; 2]).read()
            }
        };
        // the translations are blended once (over all entries, also those without a weight), not for each vertex
        let mut translate = [0.0f32; 3];
        let mut frames = [(verts, V4::splat(0.0)); MAX_FRAMEBLENDS];
        for (k, frame) in frames.iter_mut().enumerate() {
            let [s, t] = size(k);
            let lerp = blend.lerp[k];
            for (sum, t) in translate.iter_mut().zip(t) {
                *sum += lerp * t;
            }
            *frame = (verts.wrapping_add(n * blend.subframe[k]), V4::new([s[0] * lerp, s[1] * lerp, s[2] * lerp, 0.0]));
        }
        let translate = V4::new([translate[0], translate[1], translate[2], 0.0]);
        pass!(mdl_origins(&frames[..blend.count], n, translate, vertex3f));
    }
    if !normal3f.is_null() {
        let frames = blend.frames(verts, n, 1.0);
        pass!(mdl_normals(&frames[..blend.count], n, normal3f));
    }
    morph_texture_vectors(model, &blend, n, svector3f, tvector3f);
}
