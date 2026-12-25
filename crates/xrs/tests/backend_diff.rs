// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The rest of the OpenGL backend (src/backend): gl_backend.c and gl_textures.c as the original C, and with XRS_RUST
//! as the callers of the Rust. Same harness as tests/glstate_diff.rs, which tests setting state, drawing and
//! textures; difftest/backend_driver.c adds buffers and streams, framebuffers, shaders, fences, video capture,
//! reading pixels and so on, with an OpenGL that fails at random, and the rest of the texture manager.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr};
use std::sync::Mutex;
use xrs as _;

extern "C" {
    fn glstate_usegl(fake: c_int);
    fn glstate_makedata(seed: u64);
    fn glstate_compare(seed: u64) -> c_int;
    fn glstate_numevents(what: *const c_char) -> c_int;
    fn glstate_C_test_backend(seed: u64, side: c_int, n: c_int);
    fn glstate_R_test_backend(seed: u64, side: c_int, n: c_int);
    fn glstate_C_test_textures(seed: u64, side: c_int, n: c_int);
    fn glstate_R_test_textures(seed: u64, side: c_int, n: c_int);
    fn glstate_R_test_functions() -> *const c_char;
}

// the harness and both sides are full of globals
static LOCK: Mutex<()> = Mutex::new(());

type Test = unsafe extern "C" fn(u64, c_int, c_int);

fn both(c: Test, rust: Test, seeds: u64, n: c_int, needed: &[&CStr]) {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = vec![0; needed.len()];
    for seed in 1..=seeds {
        // SAFETY: the harness is locked
        unsafe {
            glstate_usegl(1);
            glstate_makedata(seed);
            c(seed, 0, n);
            rust(seed, 1, n);
            assert_eq!(glstate_compare(seed), 0, "see stderr");
            for (s, what) in seen.iter_mut().zip(needed) {
                *s += glstate_numevents(what.as_ptr());
            }
        }
    }
    for (s, what) in seen.iter().zip(needed) {
        assert!(*s > 50, "only {s} events of {what:?}");
    }
}

#[test]
fn backend() {
    let needed = [
        c"draw", c"clear", c"bufferdata", c"storage flags", c"map", c"unmap", c"buffer record", c"no buffer", c"fbo texture", c"fbo renderbuffer", c"drawbuffers", c"delete framebuffer", c"readpixels", c"blit",
        c"video frame", c"compile", c"attach", c"link", c"delete program", c"program", c"fence", c"wait", c"delete fence", c"finish", c"debug control", c"print", c"mirrored",
    ];
    both(glstate_C_test_backend, glstate_R_test_backend, 600, 800, &needed);
}

#[test]
fn textures() {
    let needed = [
        c"draw", c"teximage", c"texsubimage", c"texture record", c"no texture", c"bufferpixels", c"modified", c"delete texture", c"delete renderbuffer", c"write file", c"print", c"callback", c"texnum", c"pool", c"mode",
        c"anisotropy", c"log file", c"save", c"flags",
    ];
    both(glstate_C_test_textures, glstate_R_test_textures, 600, 800, &needed);
}

/// xrs_glfns_t in C has the functions of GlFunctions in the same order.
#[test]
fn functions() {
    // SAFETY: a constant
    let c = unsafe { CStr::from_ptr(glstate_R_test_functions()) }.to_str().unwrap().to_lowercase();
    let rust: Vec<String> = xrs::backend::GL_FUNCTION_NAMES.iter().map(|n| n.replace('_', "")).collect();
    assert_eq!(c.split_whitespace().collect::<Vec<_>>(), rust);
}
