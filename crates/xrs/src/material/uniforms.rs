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

//! What each shader program's uniforms are set to, to leave out `glUniform` calls that would change nothing.
//!
//! Why the skipped calls make no difference:
//! - A uniform belongs to a program object, and only `glUniform` on that program and linking it change it. The engine
//!   links a program once, in R_GLSL_CompilePermutation, which also empties its cache.
//! - All `glUniform` calls of the engine are in gl_rmain.c. Those after R_GLSL_CompilePermutation all come here: from
//!   Rust, or because macros there replace the names. The ones in it set samplers, which nothing else sets.
//! - They all write to the program in use, which is `r_glsl_permutation`'s.
//! - Values are compared as bits, so -0 is not 0 and NaN is itself.
//!
//! A permutation without a program (compilation failed) is not cached.

use super::env::{slot, unit, Env, Permutation};
use core::ffi::c_int;
use core::mem::size_of;

/// More than the uniforms of all kinds together, so it can't run out (and if it did, a uniform would not be cached).
const VALUES: usize = 440;

/// The values are in the order the uniforms were first set, which is the order they are used in: what a batch
/// compares is a few cache lines next to each other.
#[repr(C)]
pub struct Cache {
    /// which `locations` are not -1
    active: [u64; 2],
    /// which `units` are not -1
    active_units: u32,
    /// how many of `values` are taken
    used: u32,
    /// per uniform: its place in `values` << 5 | how many floats, or 0 if it hasn't been set
    entries: [u16; slot::COUNT],
    values: [u32; VALUES],
}

/// XRS_MATERIAL_CACHE_WORDS in xrs_material.h
const _: () = assert!(size_of::<Cache>() == 246 * 8);

/// The uniforms of the program in use
#[derive(Clone, Copy)]
pub struct Uniforms<'a> {
    env: &'a Env,
    program: *mut Permutation,
    active: [u64; 2],
    pub units: u32,
    cached: bool,
}

unsafe fn masks(p: *const Permutation) -> ([u64; 2], u32) {
    let mut active = [0; 2];
    for (i, &location) in (*p).locations.iter().enumerate() {
        active[i / 64] |= ((location >= 0) as u64) << (i % 64);
    }
    let mut units = 0;
    for i in 0..unit::COUNT {
        units |= (((*p).units[i] >= 0) as u32) << i;
    }
    (active, units)
}

impl<'a> Uniforms<'a> {
    /// # Safety
    /// `env` as the engine sets it up, with a permutation selected.
    #[inline(always)]
    pub unsafe fn current(env: &'a Env) -> Self {
        let program = *env.permutation;
        if (*program).program != 0 {
            let cache = &(*program).uniforms;
            Uniforms { env, program, active: cache.active, units: cache.active_units, cached: true }
        } else {
            let (active, units) = masks(program);
            Uniforms { env, program, active, units, cached: false }
        }
    }

    /// whether the program has this uniform
    #[inline(always)]
    pub fn has(&self, slot: usize) -> bool {
        self.active[slot / 64] >> (slot % 64) & 1 != 0
    }

    /// Sets a uniform the program has: a float, vector or matrix, by the number of floats.
    ///
    /// # Safety
    /// `has(slot)`
    #[inline(always)]
    pub unsafe fn set<const N: usize>(&self, slot: usize, v: [f32; N]) {
        let bits = v.map(f32::to_bits);
        if self.cached {
            let cache = &mut (*self.program).uniforms;
            let entry = *cache.entries.get_unchecked(slot) as usize;
            if entry & 31 == N {
                // Safety: entries are only made by `place`, with room for N values
                let old = &mut *(cache.values.as_mut_ptr().add(entry >> 5) as *mut [u32; N]);
                if old.iter().zip(&bits).fold(0, |d, (a, b)| d | (a ^ b)) == 0 {
                    return;
                }
                *old = bits;
            } else {
                cache.place(slot, &bits);
            }
        }
        self.send((*self.program).locations[slot], &v);
    }

    /// `set` if the program has it. The value is only computed then.
    ///
    /// # Safety
    /// As `current`
    #[inline(always)]
    pub unsafe fn put<const N: usize>(&self, slot: usize, v: impl FnOnce() -> [f32; N]) {
        if self.has(slot) {
            self.set(slot, v());
        }
    }

    #[inline(always)]
    unsafe fn send<const N: usize>(&self, location: c_int, v: &[f32; N]) {
        let env = self.env;
        match N {
            1 => (*env.uniform1f)(location, v[0]),
            2 => (*env.uniform2f)(location, v[0], v[1]),
            3 => (*env.uniform3f)(location, v[0], v[1], v[2]),
            4 => (*env.uniform4f)(location, v[0], v[1], v[2], v[3]),
            9 => (*env.uniform_matrix3fv)(location, 1, 0, v.as_ptr()),
            16 => (*env.uniform_matrix4fv)(location, 1, 0, v.as_ptr()),
            _ => unreachable!(),
        }
    }
}

impl Cache {
    /// the first value of a uniform
    #[cold]
    #[inline(never)]
    fn place(&mut self, slot: usize, bits: &[u32]) {
        let at = self.used as usize;
        self.entries[slot] = 0;
        if let Some(to) = self.values.get_mut(at..at + bits.len()) {
            to.copy_from_slice(bits);
            self.entries[slot] = (at << 5 | bits.len()) as u16;
            self.used += bits.len() as u32;
        }
    }
}

/// A program was linked and its uniforms looked up: none has a known value.
///
/// # Safety
/// `p` points to the engine's `r_glsl_permutation_t`.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_program(p: *mut Permutation) {
    let (active, active_units) = masks(p);
    (*p).uniforms.active = active;
    (*p).uniforms.active_units = active_units;
    (*p).uniforms.used = 0;
    (*p).uniforms.entries = [0; slot::COUNT];
}

/// `glUniform` for the C code: `count` floats to the uniform whose location is `*location`, a field of the current
/// permutation.
///
/// # Safety
/// All pointers valid, `location` in `r_glsl_permutation->loc_*`, `v` has `count` floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_uniform(env: *const Env, location: *const c_int, count: c_int, v: *const f32) {
    let u = Uniforms::current(&*env);
    let slot = location.offset_from((*u.program).locations.as_ptr()) as usize;
    if !u.has(slot) {
        return; // OpenGL ignores -1 too
    }
    match count {
        1 => u.set(slot, *(v as *const [f32; 1])),
        2 => u.set(slot, *(v as *const [f32; 2])),
        3 => u.set(slot, *(v as *const [f32; 3])),
        4 => u.set(slot, *(v as *const [f32; 4])),
        9 => u.set(slot, *(v as *const [f32; 9])),
        _ => u.set(slot, *(v as *const [f32; 16])),
    }
}
