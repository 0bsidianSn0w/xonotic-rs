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

//! Vertices, indices and uniforms that change every frame (`R_BufferData_*`): into the mapped buffers of [`stream`] if
//! the driver has them, else into buffers that are recycled after a few frames.

use super::env::{c_size, stat, Env, Global};
use super::stream::{self, kind};
use crate::material::env::bound;
use crate::sys::r_meshbuffer_t;
use core::ffi::{c_int, c_void, CStr};
use core::mem::size_of;
use core::ptr::{null, null_mut};

/// avoid reusing the same buffer objects on consecutive frames
const CYCLE: usize = 3;

struct Buffer {
    /// older buffer, to free the next time around
    purge: *mut Buffer,
    size: usize,
    /// how much is in use
    current: usize,
    buffer: *mut r_meshbuffer_t,
}

struct Buffers {
    /// which of the lists this frame uses
    cycle: usize,
    /// the newest buffer of each kind
    newest: [[*mut Buffer; kind::COUNT]; CYCLE],
}

static BUFFERS: Global<Buffers> = Global::new(Buffers { cycle: 0, newest: [[null_mut(); kind::COUNT]; CYCLE] });

/// frees a list
unsafe fn free(env: &Env, list: &mut *mut Buffer) {
    while !(*list).is_null() {
        let old = *list;
        *list = (*old).purge;
        if !(*old).buffer.is_null() {
            (env.destroybuffer)((*old).buffer);
        }
        (env.free)(old as *mut c_void);
    }
}

/// `R_BufferData_Reset`: frees all dynamic buffers
///
/// # Safety
/// `env` as the engine sets it up. Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_bufferdata_reset(env: *const Env) {
    let env = &*env;
    stream::reset(env);
    for list in (*BUFFERS.get()).newest.iter_mut().flatten() {
        free(env, list);
    }
}

/// resize buffer as needed (this actually makes a new one, the old one will be recycled next frame)
#[cold]
#[inline(never)]
unsafe fn resize(env: &Env, newest: &mut *mut Buffer, what: usize, mustgrow: bool, minsize: usize) {
    const NAMES: [&CStr; kind::COUNT] = [c"dynamicbuffervertex", c"dynamicbufferindex16", c"dynamicbufferindex32", c"dynamicbufferuniform"];
    let cvar = env.buffermegs.add(what);
    let mut megs = (*cvar).value;
    // increase the cvar if we have to (but only if we already have a buffer)
    if mustgrow && !(*newest).is_null() {
        megs *= 2.0;
    }
    megs = bound(0.25, megs, 256.0);
    while megs * 1024.0 * 1024.0 < minsize as f32 {
        megs *= 2.0;
    }
    megs = bound(0.25, megs, 256.0);
    if (*cvar).value != megs {
        (env.setcvar)(cvar, megs);
    }
    let size = c_size(megs * 1024.0 * 1024.0).clamp(131072, 256 * 1024 * 1024);
    // allocate a new buffer if the size is different (purge old one later)
    // or if we were told we must grow the buffer
    if (*newest).is_null() || (**newest).size != size || mustgrow {
        let new = (env.alloc)(size_of::<Buffer>()) as *mut Buffer;
        let isindex = what == kind::INDEX16 || what == kind::INDEX32;
        let buffer = (env.createbuffer)(null(), size, NAMES[what].as_ptr(), isindex, what == kind::UNIFORM, true, what == kind::INDEX16);
        new.write(Buffer { purge: *newest, size, current: 0, buffer });
        *newest = new;
    }
}

/// `R_BufferData_NewFrame`
///
/// # Safety
/// `env` as the engine sets it up. Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_bufferdata_newframe(env: *const Env) {
    let env = &*env;
    stream::end_frame(env);
    let b = &mut *BUFFERS.get();
    b.cycle = (b.cycle + 1) % CYCLE;
    for (what, newest) in b.newest[b.cycle].iter_mut().enumerate() {
        if !(*newest).is_null() {
            resize(env, newest, what, false, 131072);
            // free all but the newest buffer, this is how we recycle obsolete
            // buffers after they are no longer in use
            free(env, &mut (**newest).purge);
            (**newest).current = 0;
        }
    }
}

/// `R_BufferData_Store`: stores data for the draw calls of this frame, returns the buffer it is in and sets where.
///
/// # Safety
/// `env` as the engine sets it up, `data` null or `size` bytes, `what` a `r_bufferdata_type_t`. Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_bufferdata_store(env: *const Env, size: usize, data: *const c_void, what: c_int, offset: *mut c_int) -> *mut r_meshbuffer_t {
    let (env, what) = (&*env, what as usize);
    *offset = 0;
    // align size to a byte boundary appropriate for the buffer type, this
    // makes all allocations have aligned start offsets
    let align = if what == kind::UNIFORM { *env.uniformalignment as isize as usize } else { 16 };
    // (an int in the C)
    let padsize = (size.wrapping_add(align).wrapping_sub(1) & !align.wrapping_sub(1)) as c_int as isize as usize;
    if *env.persistent != 0 && *env.bufferstorage {
        if let Some(buffer) = stream::store(env, size, padsize, data, what, offset) {
            return buffer;
        }
    }
    store_recycled(env, size, padsize, data, what, offset)
}

/// without mapped buffers
unsafe fn store_recycled(env: &Env, size: usize, padsize: usize, data: *const c_void, what: usize, offset: *mut c_int) -> *mut r_meshbuffer_t {
    let b = &mut *BUFFERS.get();
    let newest = &mut b.newest[b.cycle][what];
    let full = |b: *mut Buffer| b.is_null() || (*b).current.wrapping_add(padsize) > (*b).size;
    if full(*newest) {
        resize(env, newest, what, true, padsize);
    }
    if full(*newest) {
        (env.error)(c"R_BufferData_Store: failed to create a new buffer of sufficient size\n".as_ptr());
    }
    let mem = &mut **newest;
    let at = mem.current as c_int;
    mem.current += padsize;
    // upload the data to the buffer at the chosen offset
    if at == 0 {
        (env.updatebuffer)(mem.buffer, null(), mem.size, false, 0);
    }
    (env.updatebuffer)(mem.buffer, data, size, true, at as usize);
    env.stat_max(stat::BUFFERDATACURRENT + what, mem.current);
    env.stat_max(stat::BUFFERDATASIZE + what, mem.size);
    *offset = at;
    mem.buffer
}
