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

//! gl_maxframelatency: keeps the CPU from getting more than some frames ahead of the GPU, with a fence per frame.

use core::cell::UnsafeCell;
use core::ffi::{c_int, c_void};

use super::gl::*;
use crate::glstate::GlState;

/// MAXFRAMELATENCY
const MOST: usize = 4;
/// nanoseconds; only a safety net (GPU reset, compositor weirdness)
const TIMEOUT: u64 = 100_000_000;

/// fences of presented frames, oldest first
struct Fences {
    list: [*mut c_void; MOST],
    count: usize,
}

struct Global(UnsafeCell<Fences>);
// SAFETY: only the main thread, which has the GL context, uses it
unsafe impl Sync for Global {}
static FENCES: Global = Global(UnsafeCell::new(Fences { list: [core::ptr::null_mut(); MOST], count: 0 }));

impl Fences {
    unsafe fn drop_oldest(&mut self, gl: &GlState) {
        (gl.fns.delete_sync)(self.list[0]);
        self.list.copy_within(1..self.count, 0);
        self.count -= 1;
    }
}

/// GL_FrameLatency_Reset: forgets all fences.
///
/// # Safety
/// The context that made them exists.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_latency_reset(gl: *const GlState) {
    let fences = &mut *FENCES.0.get();
    while fences.count > 0 {
        fences.drop_oldest(&*gl);
    }
}

/// GL_FrameLatency_EndFrame, right after a frame was presented
///
/// # Safety
/// The context is current.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_latency_endframe(gl: *const GlState) {
    let (gl, fences) = (&*gl, &mut *FENCES.0.get());
    // normally there is room because of the wait since the last frame, but the loading screen is updated without
    // returning to the main loop
    if fences.count == MOST {
        fences.drop_oldest(gl);
    }
    let fence = (gl.fns.fence_sync)(GL_SYNC_GPU_COMMANDS_COMPLETE, 0);
    if !fence.is_null() {
        fences.list[fences.count] = fence;
        fences.count += 1;
    }
}

/// GL_FrameLatency_Wait, right before input is sampled: blocks until the GPU has caught up.
///
/// # Safety
/// The context is current.
#[no_mangle]
pub unsafe extern "C" fn xrs_gl_latency_wait(gl: *const GlState, maxframelatency: c_int) {
    let (gl, fences) = (&*gl, &mut *FENCES.0.get());
    let queued = maxframelatency.clamp(1, MOST as c_int) as usize - 1;
    while fences.count > queued {
        (gl.fns.client_wait_sync)(fences.list[0], GL_SYNC_FLUSH_COMMANDS_BIT, TIMEOUT);
        fences.drop_oldest(gl);
    }
}
