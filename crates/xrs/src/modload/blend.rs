// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Up to four bones per vertex: each combination of bones and weights is stored once in the model, and a vertex
//! refers to it by number (after the numbers of the bones themselves).

use super::{c_byte, xrs_modload_alloc, xrs_modload_free, xrs_modload_realloc};
use crate::sys::{blendweights_s, model_s};
use core::ffi::c_void;
use core::mem::size_of;

/// The combinations of `model`. The C searches its list for every vertex; this finds them in a hash table.
pub struct Blends {
    model: *mut model_s,
    /// blend number + 1, 0 is free; a power of two in size, at most half full
    table: *mut u32,
    mask: usize,
}

impl Blends {
    /// `end` it when done; the engine frees it too if the load is aborted
    ///
    /// # Safety
    /// `model` has num_vertices > 0, num_blends 0, and room for num_vertices in data_blendweights
    pub unsafe fn begin(model: *mut model_s) -> Blends {
        let size = ((*model).surfmesh.num_vertices.max(1) as usize * 2).next_power_of_two();
        let table = xrs_modload_alloc(true, size * size_of::<u32>(), align_of::<u32>()) as *mut u32;
        Blends { model, table, mask: size - 1 }
    }

    /// # Safety
    /// not used afterwards
    pub unsafe fn end(self) {
        xrs_modload_free(self.table as *mut c_void);
    }

    /// Mod_Skeletal_AddBlend: the number for these weights, which are added if they are new. A vertex with a single
    /// weight uses the bone directly.
    ///
    /// # Safety
    /// called at most num_vertices times
    pub unsafe fn add(&mut self, w: blendweights_s) -> u16 {
        if w.influence[1] == 0 {
            return w.index[0] as u16;
        }
        let mesh = &raw mut (*self.model).surfmesh;
        let key = |w: &blendweights_s| (u32::from_ne_bytes(w.index), u32::from_ne_bytes(w.influence));
        let k = key(&w);
        let hash = (k.0 as u64 | (k.1 as u64) << 32).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut slot = (hash >> 32) as usize & self.mask;
        let number = loop {
            let entry = *self.table.add(slot);
            if entry == 0 {
                let n = (*mesh).num_blends;
                *(*mesh).data_blendweights.add(n as usize) = w;
                (*mesh).num_blends = n + 1;
                *self.table.add(slot) = n as u32 + 1;
                break n;
            }
            if key(&*(*mesh).data_blendweights.add(entry as usize - 1)) == k {
                break entry as i32 - 1;
            }
            slot = (slot + 1) & self.mask;
        };
        (*self.model).num_bones.wrapping_add(number) as u16
    }

    /// Mod_Skeletal_CompressBlend: the same for float weights, scaled so that the bytes add up to 255
    ///
    /// # Safety
    /// as `add`
    pub unsafe fn compress(&mut self, w: &Weights) -> u16 {
        if w.influence[1] == 0.0 {
            return w.bone[0] as u16;
        }
        let f = &w.influence;
        // the C adds them to a 0, which only matters for negative zeros
        let scale = 255.0 / (0.0 + f[0] + f[1] + f[2] + f[3]);
        let mut influence = f.map(|f| c_byte(f * scale));
        let mut total: i32 = influence.iter().map(|&i| i as i32).sum();
        while total > 255 {
            for i in &mut influence {
                if *i > 0 && total > 255 {
                    *i -= 1;
                    total -= 1;
                }
            }
        }
        while total < 255 {
            for i in &mut influence {
                if *i < 255 && total < 255 {
                    *i += 1;
                    total += 1;
                }
            }
        }
        self.add(blendweights_s { index: w.bone.map(|b| b as u8), influence })
    }

    /// Sets vertex `i`: its blend number, and the weights as they are (not adding up to 255).
    ///
    /// # Safety
    /// as `add`, and `i` < num_vertices
    pub unsafe fn set_vertex(&mut self, i: usize, w: &Weights) {
        let mesh = &raw mut (*self.model).surfmesh;
        *(*mesh).blends.add(i) = self.compress(w);
        *((*mesh).data_skeletalindex4ub as *mut [u8; 4]).add(i) = w.bone.map(|b| b as u8);
        *((*mesh).data_skeletalweight4ub as *mut [u8; 4]).add(i) = w.influence.map(|f| c_byte(f * 255.0));
    }
}

/// gives back the memory for blends that were not needed
///
/// # Safety
/// `m` a model with its blends set
pub unsafe fn shrink(m: *mut model_s) {
    let mesh = &raw mut (*m).surfmesh;
    if (*mesh).num_blends < (*mesh).num_vertices {
        let size = (*mesh).num_blends as usize * size_of::<blendweights_s>();
        (*mesh).data_blendweights = xrs_modload_realloc((*mesh).data_blendweights as *mut c_void, size, align_of::<blendweights_s>()) as *mut blendweights_s;
    }
}

/// the four strongest weights of a vertex, strongest first
#[derive(Clone, Copy, Default)]
pub struct Weights {
    pub bone: [i32; 4],
    pub influence: [f32; 4],
}

impl Weights {
    #[inline(always)]
    pub fn insert(&mut self, bone: i32, influence: f32) {
        if let Some(l) = self.influence.iter().position(|&f| f < influence) {
            self.influence.copy_within(l..3, l + 1);
            self.bone.copy_within(l..3, l + 1);
            self.influence[l] = influence;
            self.bone[l] = bone;
        }
    }
}
