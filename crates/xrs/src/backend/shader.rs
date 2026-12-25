// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_backend.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Compiling shaders.

use core::ffi::{c_char, c_int, c_uint, CStr};

use super::gl::*;
use crate::glstate::GlState;
use crate::vmstr::bytes;

/// MAX_INPUTLINE
const LOG: usize = 16384;

/// names of the vertex attributes, by number
const ATTRIBS: [&CStr; 10] = [
    c"Attrib_Position",
    c"Attrib_Color",
    c"Attrib_TexCoord0",
    c"Attrib_TexCoord1",
    c"Attrib_TexCoord2",
    c"Attrib_TexCoord3",
    c"Attrib_TexCoord4",
    c"Attrib_TexCoord5",
    c"Attrib_SkeletalIndex",
    c"Attrib_SkeletalWeight",
];

fn contains(text: &[u8], words: &[&str]) -> bool {
    words.iter().any(|w| text.windows(w.len()).any(|t| t == w.as_bytes()))
}
const ERROR: [&str; 3] = ["error", "ERROR", "Error"];
const WARNING: [&str; 3] = ["WARNING", "warning", "Warning"];

/// `xrs_glstage_t`: the source of a shader, in parts
#[repr(C)]
pub struct Stage {
    count: c_int,
    strings: *const *const c_char,
}

unsafe fn compile(gl: &GlState, program: c_uint, kind: u32, name: &CStr, source: &Stage) -> bool {
    let (f, env) = (&gl.fns, &*gl.env);
    let shader = (f.create_shader)(kind);
    if shader == 0 {
        return false;
    }
    (f.shader_source)(shader, source.count, source.strings, core::ptr::null());
    (f.compile_shader)(shader);
    let mut compiled = 0;
    (f.get_shaderiv)(shader, GL_COMPILE_STATUS, &mut compiled);
    let mut log = [0 as c_char; LOG];
    (f.get_shader_info_log)(shader, LOG as c_int, core::ptr::null_mut(), log.as_mut_ptr());
    let text = bytes(log.as_ptr());
    if !text.is_empty() && (contains(text, &ERROR) || contains(text, &WARNING) && *env.developer != 0 || *env.developer_extra != 0) {
        // the last string is the shader itself
        let before = core::slice::from_raw_parts(source.strings, (source.count - 1).max(0) as usize);
        let lines: usize = before.iter().map(|&s| bytes(s).iter().filter(|&&c| c == b'\n').count()).sum();
        (env.printf)(c"%s shader compile log:\n%s\n(line offset for any above warnings/errors: %i)\n".as_ptr(), name.as_ptr(), log.as_ptr(), lines as c_int);
    }
    if compiled != 0 {
        (f.attach_shader)(program, shader);
    }
    // (an attached one stays until the program is gone)
    (f.delete_shader)(shader);
    compiled != 0
}

/// GL_Backend_CompileProgram: 0 if it failed. `stages`: vertex and fragment shader, with 0 strings if there is none.
/// (The C has geometry shaders too, but the engine's headers don't define what would turn them on.)
///
/// # Safety
/// The backend is started; the strings are valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_compileprogram(gl: *const GlState, stages: *const [Stage; 2]) -> c_uint {
    const KINDS: [(u32, &CStr); 2] = [(GL_VERTEX_SHADER, c"vertex"), (GL_FRAGMENT_SHADER, c"fragment")];
    let gl = &*gl;
    let (f, env) = (&gl.fns, &*gl.env);
    let program = (f.create_program)();
    if program == 0 {
        return 0;
    }
    for (i, name) in ATTRIBS.iter().enumerate() {
        (f.bind_attrib_location)(program, i as c_uint, name.as_ptr());
    }
    (f.bind_frag_data_location)(program, 0, c"dp_FragColor".as_ptr());

    for (stage, (kind, name)) in (*stages).iter().zip(KINDS) {
        if stage.count != 0 && !compile(gl, program, kind, name, stage) {
            (f.delete_program)(program);
            return 0;
        }
    }
    (f.link_program)(program);
    let mut linked = 0;
    (f.get_programiv)(program, GL_LINK_STATUS, &mut linked);
    let mut log = [0 as c_char; LOG];
    (f.get_program_info_log)(program, LOG as c_int, core::ptr::null_mut(), log.as_mut_ptr());
    let text = bytes(log.as_ptr());
    if !text.is_empty() {
        if contains(text, &ERROR) || contains(text, &WARNING) || *env.developer_extra != 0 {
            (env.dprintf)(c"program link log:\n%s\n".as_ptr(), log.as_ptr());
        }
        // A software vertex shader is ok but a software fragment shader is way too slow. This string might be ATI
        // specific, but the R300 (Radeon 9500-9800/X300) is the most likely to use one, due to its low limits.
        if contains(text, &["fragment shader will run in software"]) {
            linked = 0;
        }
    }
    if linked == 0 {
        (f.delete_program)(program);
        return 0;
    }
    program
}

/// GL_Backend_FreeProgram
///
/// # Safety
/// The backend is started.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_freeprogram(gl: *const GlState, program: c_uint) {
    ((*gl).fns.delete_program)(program);
}
