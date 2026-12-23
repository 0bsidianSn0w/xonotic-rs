// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c and engine/matrixlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The light grid: light at points all over the map, for things that move, and a 3D texture of it.

use super::geometry::{linear_from_srgb, srgb_from_linear_lightmap};
use super::lump::*;
use crate::meshbuild::curves::c_int_from;
use crate::sys::{matrix4x4_t, q3dlightgrid_t};
use core::ffi::{c_int, c_uchar};

/// Matrix4x4_CreateScale3 and Matrix4x4_ConcatTranslate
fn scale_translate(scale: [f32; 3], translate: [f32; 3]) -> matrix4x4_t {
    let [x, y, z] = scale;
    let [tx, ty, tz] = translate;
    let a = [[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, z, 0.0], [0.0, 0.0, 0.0, 1.0f32]];
    let b = [[1.0f32, 0.0, 0.0, tx], [0.0, 1.0, 0.0, ty], [0.0, 0.0, 1.0, tz], [0.0, 0.0, 0.0, 1.0]];
    // Matrix4x4_Concat, in full: the zeros have signs, and infinite cell sizes make NaN
    let cell = |i: usize, j: usize| a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j] + a[i][3] * b[3][j];
    matrix4x4_t { m: core::array::from_fn(|i| core::array::from_fn(|j| cell(i, j))) }
}

/// Mod_Q3BSP_LoadLightGrid
///
/// The C computes the number of cells in an int. If it doesn't fit, or a side is negative, the lump is refused as
/// one of the wrong size is. A map without any model has a grid of one cell (the C crashes).
///
/// # Safety
/// `loader` and `lump` valid, xrs_q3load_header was called, the models are loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_lightgrid(loader: *const Loader, lump: *const Lump) {
    (*loader).run(|l| {
        let records = l.records::<8>(&*lump, c"Mod_Q3BSP_LoadLightGrid: funny lump size in %s")?;
        let q3 = &raw mut (*l.model).brushq3;
        let (mins, maxs) = slice((*q3).data_models, (*q3).num_models).first().map_or(([0.0; 3], [0.0; 3]), |m| (m.mins, m.maxs));
        let cellsize = (*q3).num_lightgrid_cellsize;
        let scale = cellsize.map(|c| 1.0 / c);
        let imins: [c_int; 3] = core::array::from_fn(|k| c_int_from(((mins[k] * scale[k]) as f64).ceil()));
        let imaxs: [c_int; 3] = core::array::from_fn(|k| c_int_from(((maxs[k] * scale[k]) as f64).floor()));
        let isize: [c_int; 3] = core::array::from_fn(|k| imaxs[k].wrapping_sub(imins[k]).wrapping_add(1));
        (*q3).num_lightgrid_scale = scale;
        (*q3).num_lightgrid_imins = imins;
        (*q3).num_lightgrid_imaxs = imaxs;
        (*q3).num_lightgrid_isize = isize;
        (*q3).num_lightgrid_indexfromworld = scale_translate(scale, core::array::from_fn(|k| imins[k].wrapping_neg() as f32 * cellsize[k]));

        // if lump is empty there is nothing to load, we can deal with that in the LightPoint code
        if records.is_empty() {
            return Ok(());
        }
        let filelen = (*lump).filelen;
        let bytes = isize[0].wrapping_mul(isize[1]).wrapping_mul(isize[2]).wrapping_mul(8);
        let count = isize.iter().try_fold(1usize, |n, &s| n.checked_mul(usize::try_from(s).ok()?));
        let Some(cells) = count.and_then(|n| records.get(..n)) else {
            // ignore the grid if we cannot understand it
            (l.printf)(
                c"^1Mod_Q3BSP_LoadLightGrid: invalid lightgrid lump size %i bytes, should be %i bytes (%ix%ix%i)".as_ptr(),
                filelen, bytes, isize[0], isize[1], isize[2],
            );
            return Ok(());
        };
        if cells.len() != records.len() {
            (l.printf)(c"^3Mod_Q3BSP_LoadLightGrid: Warning: calculated lightgrid size %i bytes does not match lump size %i\n".as_ptr(), bytes, filelen);
        }
        let count = cells.len();
        let out: *mut q3dlightgrid_t = l.alloc(count);
        (*q3).data_lightgrid = out;
        (*q3).num_lightgrid = count as c_int;
        if count == 0 {
            return Ok(());
        }
        let grid = core::slice::from_raw_parts_mut(out as *mut [u8; 8], count);
        // (in the fallback mode with sRGB lightmaps the brightness is fixed later through lightmapscale)
        let convert: Option<fn(u8) -> f32> = match (l.srgblightmaps != 0, l.srgbfallback != 0) {
            (true, false) => Some(linear_from_srgb),
            (false, true) => Some(srgb_from_linear_lightmap),
            _ => None,
        };
        if let Some(convert) = convert {
            let table: [u8; 256] = core::array::from_fn(|i| (convert(i as u8) * 255.0 + 0.5) as i32 as u8);
            for (o, c) in grid.iter_mut().zip(cells) {
                *o = [table[c[0] as usize], table[c[1] as usize], table[c[2] as usize], table[c[3] as usize], table[c[4] as usize], table[c[5] as usize], c[6], c[7]];
            }
        } else {
            grid.copy_from_slice(cells);
        }
        if l.lightgridtexture != 0 {
            upload(l, grid, isize, scale, imins);
        }
        Ok(())
    })
}

/// Builds a texture to hold the data for per-pixel sampling. It has 3 different kinds of data stacked in it: ambient
/// color, bent-normal light color, bent-normal light dir. Each has an extra layer of cells below and above it.
unsafe fn upload(l: &Loader, grid: &[[u8; 8]], isize: [c_int; 3], scale: [f32; 3], imins: [c_int; 3]) {
    let q3 = &raw mut (*l.model).brushq3;
    let slab = isize[0] as usize * isize[1] as usize;
    let part = slab * (isize[2] as usize + 2);
    if part * 3 * 4 > c_int::MAX as usize {
        return; // (the C's size overflows)
    }
    let size = [isize[0], isize[1], (isize[2] + 2) * 3];
    let sin = &*(l.sin as *const [f32; 320]);
    let count = grid.len();
    // (from the engine's memory, as the upload may leave through Host_Error; the C takes it from the model's pool)
    let texture: *mut [u8; 4] = l.alloc(part * 3);
    let (ambient, rest) = core::slice::from_raw_parts_mut(texture, part * 3).split_at_mut(part);
    let (diffuse, direction) = rest.split_at_mut(part);
    // no light around the colors (0, as the memory is), but a neutral unsigned normal around the directions
    direction[..slab].fill([127, 127, 127, 255]);
    direction[slab + count..].fill([127, 127, 127, 255]);
    let (ambient, diffuse) = (&mut ambient[slab..][..count], &mut diffuse[slab..][..count]);
    for ((a, d), c) in ambient.iter_mut().zip(diffuse).zip(grid) {
        let v = u64::from_le_bytes(*c);
        *a = (v as u32 | 0xff00_0000).to_le_bytes();
        *d = ((v >> 24) as u32 | 0xff00_0000).to_le_bytes();
    }
    for (o, c) in direction[slab..][..count].iter_mut().zip(grid) {
        // the angles are 0-255 for a full turn, 64 more in the table is the cosine
        let (pitch, yaw) = (c[6] as usize, c[7] as usize);
        let part = |v: f32| (v * 127.0 + 127.0) as i32 as u8;
        *o = [part(sin[64 + yaw] * sin[pitch]), part(sin[yaw] * sin[pitch]), part(sin[64 + pitch]), 255];
    }

    (*q3).lightgridtexturesize = size;
    let s = size.map(|s| s as f32);
    let offset = [0.5, 0.5, 1.5f32];
    let mut m = [[0.0f32; 4]; 4];
    for k in 0..3 {
        m[k][k] = scale[k] / s[k];
        m[k][3] = -(imins[k] as f32 - offset[k]) / s[k];
    }
    m[3][3] = 1.0;
    (*q3).lightgridworldtotexturematrix = matrix4x4_t { m };
    (*q3).lightgridtexture = (l.uploadlightgrid)(size[0], size[1], size[2], texture as *const c_uchar);
    l.free(texture);
}
