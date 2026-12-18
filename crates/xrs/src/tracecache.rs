// Copyright (C) 2002-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/collision.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The trace cache for surface line traces (replaces Collision_Cache_* in engine/collision.c). It keeps traces of
//! the current frame (and the ones before, until their slots are reused) so the bounce-grid lighting can reuse them.
//!
//! Exact port of its hashing, slot reuse, growth and hit/traced statistics, with one difference that changes
//! nothing on one thread: upstream's cache is shared unguarded by the bounce-grid photon tasks, which may run on
//! several threads (a data race). Here a lock guards the cache; the trace itself runs outside the lock, and its
//! result is stored only if its slot was not given to another trace meanwhile.

use crate::sys::{collision_extendmovelength, cvar_t, matrix4x4_t, model_t, trace_t, Collision_ClipLineToGenericEntity, Collision_ClipLineToWorld};
use std::ffi::c_void;
use std::os::raw::c_char;
use std::sync::Mutex;

extern "C" {
    static collision_cache: cvar_t;
    static identitymatrix: matrix4x4_t;
    fn xrs_mem_alloc(pool: *mut c_void, size: usize) -> *mut c_void;
    fn _Mem_Free(data: *mut c_void, filename: *const c_char, fileline: i32);
    /// r_refdef.stats[r_stat_photoncache_cached] (1) or [r_stat_photoncache_traced] (0) += 1
    fn xrs_stat_photoncache(cached: i32);
}

/// collision_cachedtrace_parameters_t (112 bytes with its tail padding, hashed as 28 words)
#[repr(C)]
#[derive(Clone, Copy)]
struct Params {
    model: *mut model_t,
    end: [f32; 3],
    start: [f32; 3],
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
    matrix: [[f32; 4]; 4],
}
const _: () = assert!(std::mem::size_of::<Params>() == 112);

/// collision_cachedtrace_t (allocated in the engine's pool like upstream, so memory statistics stay the same)
#[repr(C)]
struct Cached {
    valid: bool,
    p: Params,
    result: trace_t,
}
const _: () = assert!(std::mem::size_of::<Cached>() == 264);

struct Cache {
    pool: *mut c_void,
    array: *mut Cached,
    firstfree: i32,
    lastused: i32,
    max: i32,
    sequence: u8,
    hashsize: i32,
    hash: *mut i32,
    arrayfullhashindex: *mut u32,
    arrayhashindex: *mut u32,
    arraynext: *mut u32,
    arrayused: *mut u8,
    rebuildhash: bool,
    /// per slot: which claim owns it (a trace stores its result only into the slot it claimed)
    claims: Vec<u64>,
    nextclaim: u64,
}
// the raw pointers are only touched under the lock
unsafe impl Send for Cache {}

static CACHE: Mutex<Cache> = Mutex::new(Cache {
    pool: std::ptr::null_mut(),
    array: std::ptr::null_mut(),
    firstfree: 0,
    lastused: 0,
    max: 0,
    sequence: 0,
    hashsize: 0,
    hash: std::ptr::null_mut(),
    arrayfullhashindex: std::ptr::null_mut(),
    arrayhashindex: std::ptr::null_mut(),
    arraynext: std::ptr::null_mut(),
    arrayused: std::ptr::null_mut(),
    rebuildhash: false,
    claims: Vec::new(),
    nextclaim: 1,
});

fn lock() -> std::sync::MutexGuard<'static, Cache> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Cache {
    unsafe fn free(p: *mut c_void) {
        if !p.is_null() {
            _Mem_Free(p, c"collision.c".as_ptr(), 0);
        }
    }

    unsafe fn reset(&mut self, resetlimits: bool) {
        Self::free(self.hash as _);
        Self::free(self.array as _);
        Self::free(self.arrayfullhashindex as _);
        Self::free(self.arrayhashindex as _);
        Self::free(self.arraynext as _);
        Self::free(self.arrayused as _);
        if resetlimits || self.max == 0 {
            self.max = if collision_cache.integer != 0 { 128 } else { 1 };
        }
        self.firstfree = 1;
        self.lastused = 0;
        self.hashsize = self.max;
        let n = self.max as usize;
        self.array = xrs_mem_alloc(self.pool, n * std::mem::size_of::<Cached>()) as _;
        self.hash = xrs_mem_alloc(self.pool, self.hashsize as usize * 4) as _;
        self.arrayfullhashindex = xrs_mem_alloc(self.pool, n * 4) as _;
        self.arrayhashindex = xrs_mem_alloc(self.pool, n * 4) as _;
        self.arraynext = xrs_mem_alloc(self.pool, n * 4) as _;
        self.arrayused = xrs_mem_alloc(self.pool, n) as _;
        self.sequence = 1;
        self.rebuildhash = false;
        self.claims.clear();
        self.claims.resize(n, 0);
    }

    unsafe fn rebuild_hash(&mut self) {
        let range = self.lastused + 1;
        let sequence = self.sequence;
        let mut firstfree = self.max;
        let mut lastused = 0;
        self.rebuildhash = false;
        std::ptr::write_bytes(self.hash, 0, self.hashsize as usize);
        for index in 1..range {
            let i = index as usize;
            if *self.arrayused.add(i) == sequence {
                let hashindex = *self.arrayhashindex.add(i) as usize;
                *self.arraynext.add(i) = *self.hash.add(hashindex) as u32;
                *self.hash.add(hashindex) = index;
                lastused = index;
            } else {
                if firstfree > index {
                    firstfree = index;
                }
                *self.arrayused.add(i) = 0;
            }
        }
        self.firstfree = firstfree;
        self.lastused = lastused;
    }

    /// The slot for these parameters: Ok(result) on a hit, Err((slot, claim)) when it must be traced (slot 0
    /// is never stored into: the cache is off).
    unsafe fn lookup(&mut self, params: &Params) -> Result<trace_t, (usize, u64)> {
        if collision_cache.integer == 0 {
            xrs_stat_photoncache(0);
            return Err((0, 0));
        }
        let sequence = self.sequence;
        let fullhashindex = hash(params);
        let hashindex = (fullhashindex % self.hashsize as u32) as usize;
        let mut index = *self.hash.add(hashindex) as usize;
        while index != 0 {
            if *self.arrayfullhashindex.add(index) == fullhashindex {
                let c = &mut *self.array.add(index);
                let (a, b) = (&c.p, params);
                if a.model == b.model
                    && a.end == b.end
                    && a.start == b.start
                    && a.hitsupercontentsmask == b.hitsupercontentsmask
                    && a.skipsupercontentsmask == b.skipsupercontentsmask
                    && a.skipmaterialflagsmask == b.skipmaterialflagsmask
                    && a.matrix == b.matrix
                {
                    xrs_stat_photoncache(1);
                    *self.arrayused.add(index) = self.sequence;
                    if !c.valid {
                        // claimed by a trace on another thread that has not stored its result yet
                        return Err((0, 0));
                    }
                    return Ok(c.result);
                }
            }
            index = *self.arraynext.add(index) as usize;
        }
        xrs_stat_photoncache(0);
        // an unused slot
        let mut index = self.firstfree;
        let mut range = self.max;
        while index < range {
            if *self.arrayused.add(index as usize) == 0 {
                break;
            }
            index += 1;
        }
        if index == range {
            // all claimed, but probably some are stale...
            index = 1;
            range = self.max;
            while index < range {
                if *self.arrayused.add(index as usize) != sequence {
                    break;
                }
                index += 1;
            }
            if index < range {
                self.rebuild_hash();
            } else {
                self.max *= 2;
                self.reset(false);
                index = 1;
            }
        }
        // (upstream keeps the bucket it computed before a growth, even though the hash size changed)
        let i = index as usize;
        self.firstfree = index + 1;
        if self.lastused < index {
            self.lastused = index;
        }
        *self.arraynext.add(i) = *self.hash.add(hashindex) as u32;
        *self.hash.add(hashindex) = index;
        *self.arrayhashindex.add(i) = hashindex as u32;
        let c = &mut *self.array.add(i);
        c.valid = false;
        c.p = *params;
        *self.arrayfullhashindex.add(i) = fullhashindex;
        *self.arrayused.add(i) = self.sequence;
        let claim = self.nextclaim;
        self.nextclaim += 1;
        self.claims[i] = claim;
        Err((i, claim))
    }

    unsafe fn store(&mut self, slot: usize, claim: u64, trace: &trace_t) {
        if slot != 0 && self.claims.get(slot) == Some(&claim) {
            let c = &mut *self.array.add(slot);
            c.result = *trace;
            c.valid = true;
        }
    }
}

/// upstream's checksum over the parameter struct as 28 words, as C lays it out after its memset: the model
/// pointer, end, start, the three masks, the matrix, then 4 bytes of zeroed tail padding
fn hash(p: &Params) -> u32 {
    let mut w = [0u32; 28];
    let m = p.model as usize as u64;
    w[0] = m as u32;
    w[1] = (m >> 32) as u32;
    for k in 0..3 {
        w[2 + k] = p.end[k].to_bits();
        w[5 + k] = p.start[k].to_bits();
    }
    w[8] = p.hitsupercontentsmask as u32;
    w[9] = p.skipsupercontentsmask as u32;
    w[10] = p.skipmaterialflagsmask as u32;
    for r in 0..4 {
        for c in 0..4 {
            w[11 + r * 4 + c] = p.matrix[r][c].to_bits();
        }
    }
    // w[27]: the padding, 0
    let mut h = 0u32;
    for (i, x) in w.iter().enumerate() {
        h = h.wrapping_add(x.wrapping_mul(1 + i as u32));
    }
    h
}

fn params(model: *mut model_t, matrix: &matrix4x4_t, start: *const f32, end: *const f32, hit: i32, skip: i32, skipmat: i32) -> Params {
    unsafe {
        Params {
            model,
            end: *(end as *const [f32; 3]),
            start: *(start as *const [f32; 3]),
            hitsupercontentsmask: hit,
            skipsupercontentsmask: skip,
            skipmaterialflagsmask: skipmat,
            matrix: matrix.m,
        }
    }
}

/// `Collision_Cache_Reset`
///
/// # Safety
/// After xrs_cache_init.
#[no_mangle]
pub unsafe extern "C" fn xrs_cache_reset(resetlimits: bool) {
    lock().reset(resetlimits);
}

/// `Collision_Cache_Init`
///
/// # Safety
/// `mempool` is an engine memory pool.
#[no_mangle]
pub unsafe extern "C" fn xrs_cache_init(mempool: *mut c_void) {
    let mut c = lock();
    c.pool = mempool;
    c.reset(true);
}

/// `Collision_Cache_NewFrame`
///
/// # Safety
/// After xrs_cache_init.
#[no_mangle]
pub unsafe extern "C" fn xrs_cache_newframe() {
    let mut c = lock();
    if collision_cache.integer != 0 {
        if c.max < 128 {
            c.reset(true);
        }
    } else if c.max > 1 {
        c.reset(true);
    }
    // rebuild the hash if the sequence would overflow a byte, otherwise increment
    if c.sequence == 255 {
        c.rebuild_hash();
        c.sequence = 1;
    } else {
        c.rebuildhash = true;
        c.sequence += 1;
    }
}

/// `Collision_Cache_ClipLineToGenericEntitySurfaces`
///
/// # Safety
/// As the C.
#[no_mangle]
pub unsafe extern "C" fn xrs_cache_clip_line_to_generic_entity_surfaces(
    trace: *mut trace_t, model: *mut model_t, matrix: *mut matrix4x4_t, inversematrix: *mut matrix4x4_t,
    start: *const f32, end: *const f32, hit: i32, skip: i32, skipmat: i32,
) {
    let p = params(model, &*matrix, start, end, hit, skip, skipmat);
    let found = lock().lookup(&p);
    match found {
        Ok(r) => *trace = r,
        Err((slot, claim)) => {
            let zero = [0f32; 3];
            Collision_ClipLineToGenericEntity(
                trace, model, std::ptr::null(), std::ptr::null(), zero.as_ptr(), zero.as_ptr(), 0, matrix, inversematrix,
                start, end, hit, skip, skipmat, collision_extendmovelength.value, true,
            );
            lock().store(slot, claim, &*trace);
        }
    }
}

/// `Collision_Cache_ClipLineToWorldSurfaces`
///
/// # Safety
/// As the C.
#[no_mangle]
pub unsafe extern "C" fn xrs_cache_clip_line_to_world_surfaces(
    trace: *mut trace_t, model: *mut model_t, start: *const f32, end: *const f32, hit: i32, skip: i32, skipmat: i32,
) {
    let p = params(model, &identitymatrix, start, end, hit, skip, skipmat);
    let found = lock().lookup(&p);
    match found {
        Ok(r) => *trace = r,
        Err((slot, claim)) => {
            Collision_ClipLineToWorld(trace, model, start, end, hit, skip, skipmat, collision_extendmovelength.value, true);
            lock().store(slot, claim, &*trace);
        }
    }
}
