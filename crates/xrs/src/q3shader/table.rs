// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The shaders by name: Q3Shader_AddToHash and the lookup of Mod_LookupQ3Shader.
//!
//! A shader_t is 4.6 KB, nearly all of it empty layers, and a game has thousands of shaders of which a map uses some
//! dozens: most of the time the C spends on loading them goes into touching new memory. So shaders are parsed into
//! one buffer and stored without the layers they don't have. The first lookup of a shader makes the whole
//! shader_t, which then stays valid as long as the table, as in the C.
//!
//! What can be found, and what each redeclaration prints, is the same, including the C's treatment of a shader with
//! an empty name: an empty bucket counts as holding a zeroed shader of that name, and a last entry with an empty
//! name is overwritten by the next shader of the bucket.

use super::types::{Layer, Shader, MAXLAYERS};
use super::text;
use crate::msg::crc::crc_block_case_insensitive;
use crate::sys::Con_DPrintf;
use core::ffi::{c_char, c_void, CStr};
use core::mem::{offset_of, size_of};
use core::ptr::{addr_of_mut, null_mut};

/// Q3SHADER_HASH_SIZE
const BUCKETS: usize = 1021;
/// bytes allocated at a time
const BLOCK: usize = 65536;
/// where the layers of a shader_t start and end
const LAYERS: usize = offset_of!(Shader, layers);
const TAIL: usize = LAYERS + MAXLAYERS * size_of::<Layer>();

extern "C" {
    /// Mem_Alloc(pool, size): zeroed
    fn xrs_mem_alloc(pool: *mut c_void, size: usize) -> *mut c_void;
}

#[repr(C)]
struct Entry {
    next: *mut Entry,
    /// the shader_t without its last MAXLAYERS - `layers` layers, which are zero
    packed: *mut u8,
    /// all of it, once it was looked up
    full: *mut Shader,
    /// of the name, to skip others without comparing text
    crc: u16,
    layers: u16,
    killed: bool,
}

impl Entry {
    /// the parts of `packed` up to the last layer and behind the layers
    unsafe fn parts(&self) -> [&[u8]; 2] {
        let head = LAYERS + self.layers as usize * size_of::<Layer>();
        [core::slice::from_raw_parts(self.packed, head), core::slice::from_raw_parts(self.packed.add(head), size_of::<Shader>() - TAIL)]
    }
    unsafe fn name(&self) -> &[u8] {
        text(&*(self.packed as *const [c_char; 64]))
    }
}

/// What the engine keeps as q3shader_data: zeroed memory of xrs_q3shaders_tablesize() bytes, then xrs_q3shaders_init.
#[repr(C)]
pub struct Table {
    pool: *mut c_void,
    block: *mut u8,
    block_left: usize,
    buckets: [*mut Entry; BUCKETS],
    /// the shader being parsed, all zero before
    blank: Shader,
    /// always zero: what an empty bucket has under the name ""
    empty: Shader,
}

impl Table {
    /// `n` zeroed bytes, aligned to 8. Valid as long as the table.
    pub(super) unsafe fn alloc(&mut self, n: usize) -> *mut u8 {
        let n = (n + 7) & !7;
        if n > self.block_left {
            self.block = xrs_mem_alloc(self.pool, BLOCK.max(n)) as *mut u8;
            self.block_left = BLOCK.max(n);
        }
        let p = self.block;
        self.block = p.add(n);
        self.block_left -= n;
        p
    }

    /// The zeroed shader to parse into, for `add` or `discard`.
    pub(super) fn blank(&mut self) -> *mut Shader {
        &mut self.blank
    }

    /// Clears the blank shader again, which has `layers` layers.
    pub(super) unsafe fn discard(&mut self, layers: usize) {
        let p = self.blank() as *mut u8;
        p.write_bytes(0, LAYERS + layers * size_of::<Layer>());
        p.add(TAIL).write_bytes(0, size_of::<Shader>() - TAIL);
    }

    /// The entry of this name, or null, and the last one of the bucket.
    unsafe fn find(&self, name: &[u8], crc: u16) -> (*mut Entry, *mut Entry) {
        let mut last = null_mut();
        let mut entry = self.buckets[crc as usize % BUCKETS];
        while !entry.is_null() && ((*entry).crc != crc || !(*entry).name().eq_ignore_ascii_case(name)) {
            last = entry;
            entry = (*entry).next;
        }
        (entry, last)
    }

    /// Q3Shader_AddToHash of the blank shader. `layers` is how many layers were written, which is more than numlayers
    /// if it is killed.
    pub(super) unsafe fn add(&mut self, layers: usize) {
        let shader = self.blank();
        let nameptr = (*shader).name.as_ptr();
        let name = text(&(*shader).name);
        let killed = (*shader).dpshaderkill;
        // all of the blank shader that isn't zero, as bytes: the padding is zero too, like the C's
        let blank = shader as *const u8;
        let parts = [core::slice::from_raw_parts(blank, LAYERS + layers * size_of::<Layer>()), core::slice::from_raw_parts(blank.add(TAIL), size_of::<Shader>() - TAIL)];
        let crc = crc_block_case_insensitive(name);
        let (mut entry, last) = self.find(name, crc);
        let empty = last.is_null() && name.is_empty() && entry.is_null();
        if empty || !entry.is_null() {
            // redeclaration: a killed shader never replaces one, and is always replaced
            if killed {
                return self.discard(layers);
            }
            if empty || !(*entry).killed {
                // The C compares everything but the name (Q3SHADERINFO_COMPARE_START to _END). That includes the
                // addresses of the texture names, so two shaders with textures always mismatch, and a layer is
                // never all zero (its tcgen isn't), so shaders with more layers do too.
                const START: usize = offset_of!(Shader, surfaceparms);
                if !empty && (*entry).layers as usize == layers && (*entry).parts()[0][START..] == parts[0][START..] && (*entry).parts()[1] == parts[1] {
                    Con_DPrintf(c"Shader '%s' already defined\n".as_ptr(), nameptr);
                } else {
                    Con_DPrintf(c"Shader '%s' already defined, ignoring mismatching redeclaration\n".as_ptr(), nameptr);
                }
                return self.discard(layers);
            }
        } else if !last.is_null() && (*last).name().is_empty() {
            entry = last;
        } else {
            entry = self.alloc(size_of::<Entry>()) as *mut Entry;
            if last.is_null() {
                self.buckets[crc as usize % BUCKETS] = entry;
            } else {
                (*last).next = entry;
            }
        }
        let packed = self.alloc(parts[0].len() + parts[1].len());
        packed.copy_from_nonoverlapping(parts[0].as_ptr(), parts[0].len());
        packed.add(parts[0].len()).copy_from_nonoverlapping(parts[1].as_ptr(), parts[1].len());
        (*entry).packed = packed;
        (*entry).crc = crc;
        (*entry).layers = layers as u16;
        (*entry).killed = killed;
        self.discard(layers);
    }

    unsafe fn lookup(&mut self, name: &[u8]) -> *mut Shader {
        let (entry, last) = self.find(name, crc_block_case_insensitive(name));
        if entry.is_null() {
            return if last.is_null() && name.is_empty() { &mut self.empty } else { null_mut() };
        }
        if (*entry).full.is_null() {
            let full = self.alloc(size_of::<Shader>());
            let [head, tail] = (*entry).parts();
            full.copy_from_nonoverlapping(head.as_ptr(), head.len());
            full.add(TAIL).copy_from_nonoverlapping(tail.as_ptr(), tail.len());
            (*entry).full = full as *mut Shader;
        }
        (*entry).full
    }
}

/// How much memory a table takes.
#[no_mangle]
pub extern "C" fn xrs_q3shaders_tablesize() -> usize {
    size_of::<Table>()
}

/// Prepares a table whose shaders are allocated from `pool`.
///
/// # Safety
/// `table` is zeroed memory of that size, aligned to 8.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3shaders_init(table: *mut Table, pool: *mut c_void) {
    addr_of_mut!((*table).pool).write(pool);
}

/// Mod_LookupQ3Shader: the shader of this name (in any case), or null
///
/// # Safety
/// `table` is initialized, `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3shaders_find(table: *mut Table, name: *const c_char) -> *mut Shader {
    (*table).lookup(CStr::from_ptr(name).to_bytes())
}

/// How many shaders the table holds (for tests).
///
/// # Safety
/// `table` is initialized.
pub unsafe fn count(table: *const Table) -> usize {
    let mut n = 0;
    for &b in &(&*table).buckets {
        let mut e = b;
        while !e.is_null() {
            n += 1;
            e = (*e).next;
        }
    }
    n
}
