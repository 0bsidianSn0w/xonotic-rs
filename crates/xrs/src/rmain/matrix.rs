// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! `R_EntityMatrix`: the matrices from an entity to the view and the screen.

use super::env::Env;
use crate::material::env::slot;
use crate::material::uniforms::Uniforms;
use crate::matrix::Matrix4x4;

/// `Matrix4x4_ToArrayFloatGL`: column by column
#[inline(always)]
fn to_gl(m: &Matrix4x4) -> [f32; 16] {
    core::array::from_fn(|i| m.m[i % 4][i / 4])
}

/// `R_EntityMatrix` behind the C's early return: `matrix` is another one than before, or the view changed.
///
/// # Safety
/// `env` as the engine sets it up. `matrix` may be `env.modelmatrix`.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_entitymatrix(env: *const Env, matrix: *const Matrix4x4) {
    let env = &*env;
    let model = *matrix;
    *env.modelmatrixchanged = false;
    *env.modelmatrix = model;
    let modelview = (*env.viewmatrix).concat(&model);
    let modelviewprojection = (*env.projectionmatrix).concat(&modelview);
    *env.modelviewmatrix = modelview;
    *env.modelviewprojectionmatrix = modelviewprojection;
    let (modelview, modelviewprojection) = (to_gl(&modelview), to_gl(&modelviewprojection));
    *env.modelview16f = modelview;
    *env.modelviewprojection16f = modelviewprojection;
    let material = &*env.material;
    if !(*material.permutation).is_null() {
        let uniforms = Uniforms::current(material);
        uniforms.put(slot::MODEL_VIEW_PROJECTION_MATRIX, || modelviewprojection);
        uniforms.put(slot::MODEL_VIEW_MATRIX, || modelview);
    }
}
