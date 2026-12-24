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

//! Streaming through persistently mapped buffers.
//!
//! Each buffer is filled front to back across as many frames as it holds (one 4 MB vertex buffer holds dozens of
//! frames), so uploads are a memcpy with no GL call. A full buffer is retired; at the end of that frame it gets a
//! fence, after every command that can read it, and it is written again only once that fence has signalled. The CPU
//! never waits for the GPU: when no retired buffer is free yet, another buffer is made (up to [`MOST`] per kind; past
//! that the oldest one is waited for, a case that needs a GPU many frames behind).

use super::env::{c_size, stat, Env, Global, Sync};
use crate::material::env::bound;
use crate::sys::r_meshbuffer_t;
use core::ffi::{c_int, c_void, CStr};
use core::ptr::{copy_nonoverlapping, null_mut};

/// `r_bufferdata_type_t`
pub mod kind {
    pub const VERTEX: usize = 0;
    pub const INDEX16: usize = 1;
    pub const INDEX32: usize = 2;
    pub const UNIFORM: usize = 3;
    pub const COUNT: usize = 4;
}

/// R_STREAM_MAX
const MOST: usize = 16;

const GL_SYNC_GPU_COMMANDS_COMPLETE: u32 = 0x9117;
const GL_SYNC_FLUSH_COMMANDS_BIT: u32 = 1;
const GL_ALREADY_SIGNALED: u32 = 0x911A;
const GL_CONDITION_SATISFIED: u32 = 0x911C;

#[derive(Clone, Copy)]
struct Stream {
    /// `mapped` is where to write
    buffer: *mut r_meshbuffer_t,
    /// bytes in use
    current: usize,
    /// set at the end of the frame it was retired in; free again once signalled
    fence: Sync,
    /// full, gets its fence at the end of this frame
    retired: bool,
}

/// the buffers of one kind
#[derive(Clone, Copy)]
struct Streams {
    list: [Stream; MOST],
    count: usize,
    current: Option<usize>,
}

const NONE: Stream = Stream { buffer: null_mut(), current: 0, fence: null_mut(), retired: false };
static STREAMS: Global<[Streams; kind::COUNT]> = Global::new([Streams { list: [NONE; MOST], count: 0, current: None }; kind::COUNT]);

/// frees all of them
pub(super) unsafe fn reset(env: &Env) {
    for s in &mut *STREAMS.get() {
        for st in &mut s.list[..s.count] {
            if !st.fence.is_null() {
                (*env.deletesync)(st.fence);
            }
            (env.destroybuffer)(st.buffer);
            *st = NONE;
        }
        s.count = 0;
        s.current = None;
    }
}

/// end of frame: fences the buffers retired in it
pub(super) unsafe fn end_frame(env: &Env) {
    for s in &mut *STREAMS.get() {
        let mut i = 0;
        while i < s.count {
            let st = &mut s.list[i];
            if st.retired {
                st.fence = (*env.fencesync)(GL_SYNC_GPU_COMMANDS_COMPLETE, 0);
                st.retired = false;
                if st.fence.is_null() {
                    // can't know when it is free: drop it (GL keeps the storage while in use)
                    (env.destroybuffer)(st.buffer);
                    s.count -= 1;
                    s.list[i] = s.list[s.count];
                    s.list[s.count] = NONE;
                    if s.current == Some(s.count) {
                        s.current = Some(i);
                    }
                    continue;
                }
            }
            i += 1;
        }
    }
}

/// whether the GPU is done with it, after waiting for at most `timeout` nanoseconds
unsafe fn signalled(env: &Env, st: &mut Stream, timeout: u64) -> bool {
    if st.fence.is_null() {
        return true;
    }
    let r = (*env.clientwaitsync)(st.fence, if timeout != 0 { GL_SYNC_FLUSH_COMMANDS_BIT } else { 0 }, timeout);
    if r != GL_ALREADY_SIGNALED && r != GL_CONDITION_SATISFIED {
        return false;
    }
    (*env.deletesync)(st.fence);
    st.fence = null_mut();
    st.current = 0;
    true
}

/// a buffer of this kind with room for `minsize` bytes, if one can be had
#[cold]
#[inline(never)]
unsafe fn acquire(env: &Env, s: &mut Streams, what: usize, minsize: usize) -> Option<usize> {
    const NAMES: [&CStr; kind::COUNT] = [c"streamvertex", c"streamindex16", c"streamindex32", c"streamuniform"];
    let mut oldest = None;
    for i in 0..s.count {
        let st = &mut s.list[i];
        if s.current == Some(i) || st.retired || (*st.buffer).size < minsize {
            continue;
        }
        if signalled(env, st, 0) {
            return Some(i);
        }
        // one in flight, for the case that all are
        oldest = oldest.or(Some(i));
    }
    if s.count < MOST {
        let mut size = c_size(bound(0.25, (*env.buffermegs.add(what)).value, 256.0) * 1024.0 * 1024.0);
        while size < minsize {
            size *= 2;
        }
        let buffer = (env.createstream)(size, NAMES[what].as_ptr(), what == kind::INDEX16 || what == kind::INDEX32, what == kind::UNIFORM, what == kind::INDEX16);
        if buffer.is_null() {
            return None;
        }
        s.list[s.count] = Stream { buffer, ..NONE };
        s.count += 1;
        return Some(s.count - 1);
    }
    // every buffer is in flight: wait for the oldest
    oldest.filter(|&i| signalled(env, &mut s.list[i], 1_000_000_000))
}

/// Stores data in a stream buffer and sets where; None when streaming is not available.
#[inline(always)]
pub(super) unsafe fn store(env: &Env, size: usize, padsize: usize, data: *const c_void, what: usize, offset: *mut c_int) -> Option<*mut r_meshbuffer_t> {
    let s = &mut (*STREAMS.get())[what];
    let i = match s.current {
        Some(i) if s.list[i].current.wrapping_add(padsize) <= (*s.list[i].buffer).size => i,
        full => {
            if let Some(i) = full {
                s.list[i].retired = true;
            }
            // (the C forgets the current one only after it looked for another)
            let next = acquire(env, s, what, padsize);
            s.current = next;
            next?
        }
    };
    let st = &mut s.list[i];
    let buffer = &*st.buffer;
    if !data.is_null() {
        copy_nonoverlapping(data as *const u8, (buffer.mapped as *mut u8).add(st.current), size);
    }
    *offset = st.current as c_int;
    st.current += padsize;
    env.stat_max(stat::BUFFERDATACURRENT + what, st.current);
    env.stat_max(stat::BUFFERDATASIZE + what, buffer.size);
    Some(st.buffer)
}
