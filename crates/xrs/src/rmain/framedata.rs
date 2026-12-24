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

//! Memory for data that is only needed while a frame is rendered (`R_FrameData_*`): one block, used from front to back.

use super::env::{c_size, stat, Env, Global};
use crate::material::env::bound;
use core::ffi::c_void;
use core::ptr::null_mut;

/// the start of a block
#[repr(C)]
struct Block {
    /// older block, to free in the next frame
    purge: *mut Block,
    size: usize,
    /// how much is in use
    current: usize,
    /// what is allocated after the mark can be freed again
    mark: usize,
    /// how large the whole block is
    wantedsize: usize,
    /// aligned to 16 bytes
    data: *mut u8,
}

/// What there is before the first block: one that is full, so that an allocation doesn't have to look for it.
static NONE: Global<Block> = Global::new(Block { purge: null_mut(), size: 0, current: 1, mark: 1, wantedsize: 0, data: null_mut() });

/// a block or `NONE`
static NEWEST: Global<*mut Block> = Global::new(NONE.get());

unsafe fn resize(env: &Env, mustgrow: bool) {
    let newest = NEWEST.get();
    let wantedsize = c_size((*env.framedatasize).value * 1024.0 * 1024.0).clamp(65536, 1000 * 1024 * 1024);
    if (**newest).wantedsize != wantedsize || mustgrow {
        let block = (env.alloc)(wantedsize) as *mut Block;
        let start = (block.add(1) as usize + 15) & !15;
        let purge = if *newest == NONE.get() { null_mut() } else { *newest };
        let size = block as usize + wantedsize - start;
        block.write(Block { purge, size, current: 0, mark: 0, wantedsize, data: (block as *mut u8).add(start - block as usize) });
        *newest = block;
    }
}

/// `R_FrameData_Reset`: frees everything.
///
/// # Safety
/// `env` as the engine sets it up. Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_framedata_reset(env: *const Env) {
    let newest = NEWEST.get();
    let mut block = core::mem::replace(&mut *newest, NONE.get());
    while block != NONE.get() && !block.is_null() {
        let next = (*block).purge;
        ((*env).free)(block as *mut c_void);
        block = next;
    }
}

/// `R_FrameData_NewFrame`: what the last frame allocated is free again.
///
/// # Safety
/// `env` as the engine sets it up. Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_framedata_newframe(env: *const Env) {
    let env = &*env;
    resize(env, false);
    let block = *NEWEST.get();
    // if we ran out of space on the last frame, free the old memory now
    while !(*block).purge.is_null() {
        let old = (*block).purge;
        (*block).purge = (*old).purge;
        (env.free)(old as *mut c_void);
    }
    (*block).current = 0;
    (*block).mark = 0;
}

/// Out of space: allocates another block, twice as large. There is no upper bound, we'll fail to allocate memory
/// eventually and just die.
#[cold]
#[inline(never)]
unsafe fn grow(env: &Env) {
    // if we try to allocate more than this we could overflow, better to loop until we error out on allocation failure
    const MOST: f32 = if size_of::<usize>() >= 8 { (1u64 << 42) as f32 } else { 1024.0 };
    (env.setcvar)(env.framedatasize, bound(0.25, (*env.framedatasize).value * 2.0, MOST));
    resize(env, true);
}

/// `R_FrameData_Alloc`: aligned to 16 bytes, not cleared.
///
/// # Safety
/// `env` as the engine sets it up. Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_framedata_alloc(env: *const Env, size: usize) -> *mut c_void {
    let env = &*env;
    let size = size.wrapping_add(15) & !15;
    let mut block = *NEWEST.get();
    while (*block).current.wrapping_add(size) > (*block).size {
        grow(env);
        block = *NEWEST.get();
    }
    let block = &mut *block;
    let data = block.data.add(block.current);
    block.current += size;
    env.stat_max(stat::FRAMEDATACURRENT, block.current);
    env.stat_max(stat::FRAMEDATASIZE, block.size);
    data as *mut c_void
}

/// `R_FrameData_SetMark`
///
/// # Safety
/// Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_framedata_setmark() {
    let block = &mut **NEWEST.get();
    block.mark = block.current;
}

/// `R_FrameData_ReturnToMark`: frees what was allocated after the mark.
///
/// # Safety
/// Main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_framedata_returntomark() {
    let block = &mut **NEWEST.get();
    block.current = block.mark;
}
