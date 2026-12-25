// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/wad.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Archives of pictures: Quake's gfx.wad, and the texture files of Half-Life maps (replaces engine/wad.c).
//!
//! The names are next to each other and compared as numbers. Of lumps with the same name the first counts.
//! The C believed all positions and sizes; what is outside of its file isn't found here.

use crate::fsys::engine::xrs_fs_poolalloc;
use crate::fsys::load::xrs_fs_loadfile;
use crate::fsys::open::{xrs_fs_close, xrs_fs_openvirtualfile};
use crate::fsys::read::{xrs_fs_read, xrs_fs_seek};
use crate::fsys::types::{xrs_fs_free, QFile};
use crate::sys::Con_Printf;
use core::ffi::{c_char, c_int, c_void};
use core::ptr::{addr_of_mut, null_mut};

/// wadinfo_t: the id, the number of lumps, where their table is
const HEADER: usize = 12;
/// lumpinfo_t: filepos, disksize, size, 4 bytes, the name
const LUMP: usize = 32;
const NAME: usize = 16;
/// the bytes of a name
type Name = u128;
const SEEK_SET: c_int = 0;

macro_rules! error_text {
    ($text:literal) => {
        concat!("^1", $text, "\0").as_ptr() as *const c_char
    };
}

struct Lump {
    filepos: i32,
    disksize: i32,
    size: i32,
}
struct Lumps {
    /// in lower case and filled up with zeros
    names: Vec<Name>,
    lumps: Vec<Lump>,
}
impl Lumps {
    fn get(&self, name: Name) -> Option<&Lump> {
        self.names.iter().position(|&n| n == name).map(|i| &self.lumps[i])
    }
}

struct TextureWad {
    /// stays open
    file: *mut QFile,
    lumps: Lumps,
}

/// gfx.wad, all of it; null if it isn't loaded
static mut GFX: *mut u8 = null_mut();
static mut GFX_SIZE: usize = 0;
static mut GFX_LUMPS: Lumps = Lumps { names: Vec::new(), lumps: Vec::new() };
static mut TEXTURE_WADS: Vec<TextureWad> = Vec::new();

fn int(data: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

/// W_CleanupName: in lower case, with zeros behind it
fn clean(name: [u8; NAME]) -> Name {
    let end = name.iter().position(|&c| c == 0).unwrap_or(NAME);
    let mut out = [0; NAME];
    for (out, c) in out.iter_mut().zip(&name[..end]) {
        *out = c.to_ascii_lowercase();
    }
    Name::from_ne_bytes(out)
}

/// # Safety
/// `name` is NUL-terminated.
unsafe fn clean_c(name: *const c_char) -> Name {
    let mut bytes = [0; NAME];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = *name.add(i) as u8;
        if *b == 0 {
            break;
        }
    }
    clean(bytes)
}

/// W_SwapLumps: a table of lumps
fn read_table(table: &[u8]) -> Lumps {
    let lumps = table.chunks_exact(LUMP);
    Lumps {
        names: lumps.clone().map(|l| clean(l[LUMP - NAME..].try_into().unwrap())).collect(),
        lumps: lumps.map(|l| Lump { filepos: int(l, 0), disksize: int(l, 4), size: int(l, 8) }).collect(),
    }
}

/// W_UnloadAll
///
/// # Safety
/// On the main thread, as all of this; nothing of what xrs_wad_lump gave is used any more.
#[no_mangle]
pub unsafe extern "C" fn xrs_wad_unload() {
    if !GFX.is_null() {
        xrs_fs_free(GFX as _);
    }
    GFX = null_mut();
    GFX_SIZE = 0;
    GFX_LUMPS = Lumps { names: Vec::new(), lumps: Vec::new() };
    for wad in core::mem::take(&mut *addr_of_mut!(TEXTURE_WADS)) {
        xrs_fs_close(wad.file);
    }
}

unsafe fn load_gfx(pool: *mut c_void) {
    let mut size = 0;
    let data = xrs_fs_loadfile(c"gfx.wad".as_ptr(), pool, false, &mut size);
    if data.is_null() {
        return;
    }
    let all = core::slice::from_raw_parts(data, size as usize);
    if !all.starts_with(b"WAD2") {
        Con_Printf(c"gfx.wad doesn't have WAD2 id\n".as_ptr());
        xrs_fs_free(data as _);
        return;
    }
    GFX = data;
    GFX_SIZE = all.len();
    if all.len() >= HEADER {
        // as many lumps as are there
        let table = usize::try_from(int(all, 8)).ok().and_then(|at| all.get(at..)).unwrap_or(&[]);
        let count = (int(all, 4).max(0) as usize).min(table.len() / LUMP);
        GFX_LUMPS = read_table(&table[..count * LUMP]);
    }
}

/// W_GetLumpName: a lump of gfx.wad, which is loaded to `pool` if it isn't yet; null if it isn't there
///
/// # Safety
/// `name` is NUL-terminated, `size` null or valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_wad_lump(pool: *mut c_void, name: *const c_char, size: *mut i64) -> *mut u8 {
    if GFX.is_null() {
        load_gfx(pool);
    }
    let Some(lump) = (*addr_of_mut!(GFX_LUMPS)).get(clean_c(name)) else { return null_mut() };
    if lump.filepos < 0 || lump.size < 0 || lump.filepos as usize + lump.size as usize > GFX_SIZE {
        return null_mut();
    }
    if !size.is_null() {
        *size = lump.size as i64;
    }
    GFX.add(lump.filepos as usize)
}

/// W_LoadTextureWadFile: opens a texture file; its textures are found after those of the files before it
///
/// # Safety
/// `filename` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_wad_load_textures(filename: *const c_char, complain: c_int) {
    let file = xrs_fs_openvirtualfile(filename, false);
    if file.is_null() {
        if complain != 0 {
            Con_Printf(error_text!("W_LoadTextureWadFile: couldn't find %s\n"), filename);
        }
        return;
    }
    if let Some(lumps) = read_texture_wad(file, filename) {
        (*addr_of_mut!(TEXTURE_WADS)).push(TextureWad { file, lumps });
    } else {
        xrs_fs_close(file);
    }
}

unsafe fn read_texture_wad(file: *mut QFile, filename: *const c_char) -> Option<Lumps> {
    let mut header = [0u8; HEADER];
    if xrs_fs_read(file, header.as_mut_ptr() as _, HEADER) != HEADER as i64 {
        Con_Printf(error_text!("W_LoadTextureWadFile: unable to read wad header\n"));
        return None;
    }
    if !header.starts_with(b"WAD3") {
        Con_Printf(error_text!("W_LoadTextureWadFile: Wad file %s doesn't have WAD3 id\n"), filename);
        return None;
    }
    let count = int(&header, 4);
    if !(1..=65536).contains(&count) {
        Con_Printf(error_text!("W_LoadTextureWadFile: invalid number of lumps (%i)\n"), count);
        return None;
    }
    if xrs_fs_seek(file, int(&header, 8) as i64, SEEK_SET) != 0 {
        Con_Printf(error_text!("W_LoadTextureWadFile: unable to seek to lump table\n"));
        return None;
    }
    let mut table = vec![0u8; count as usize * LUMP];
    if xrs_fs_read(file, table.as_mut_ptr() as _, table.len()) != table.len() as i64 {
        Con_Printf(error_text!("W_LoadTextureWadFile: unable to read lump table\n"));
        return None;
    }
    Some(read_table(&table))
}

/// W_ConvertWAD3TextureBGRA: a texture (miptex_t with its palette) as BGRA pixels in memory of `pool`; null if
/// something is wrong with it. Its size as it says goes to `width` and `height` in any case.
///
/// # Safety
/// `data` has `size` bytes, `width` and `height` are valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_wad_convert_texture(pool: *mut c_void, data: *const u8, size: c_int, width: *mut c_int, height: *mut c_int) -> *mut u8 {
    let data = if size > 0 { core::slice::from_raw_parts(data, size as usize) } else { &[] };
    convert(pool, data, &mut *width, &mut *height)
}

unsafe fn convert(pool: *mut c_void, data: &[u8], width: &mut c_int, height: &mut c_int) -> *mut u8 {
    // the name, the size, 4 positions
    let field = |i: usize| if data.len() >= NAME + 4 * i + 4 { int(data, NAME + 4 * i) } else { -1 };
    (*width, *height) = (field(0), field(1));
    let (w, h) = (*width, *height);
    if !(0..=4096).contains(&w) || !(0..=4096).contains(&h) {
        return null_mut();
    }
    // the picture and its 3 smaller versions follow each other, then come 2 bytes and the palette
    let at = [40, 40 + w * h, 40 + w * h + w / 2 * h / 2, 40 + w * h + w / 2 * h / 2 + w / 4 * h / 4];
    if (0..4).any(|i| field(2 + i) != at[i]) {
        return null_mut();
    }
    let palette = (at[3] + w / 8 * h / 8 + 2) as usize;
    let Some(palette) = data.get(palette..palette + 768) else { return null_mut() };
    let count = (w * h) as usize;
    let out = xrs_fs_poolalloc(pool, count * 4) as *mut [u8; 4];
    if out.is_null() {
        return null_mut();
    }
    let mut colors = [[0u8; 4]; 256];
    for (color, p) in colors.iter_mut().zip(palette.chunks_exact(3)) {
        *color = [p[2], p[1], p[0], 255];
    }
    if data[0] == b'{' {
        // the last color is a hole
        colors[255] = [0; 4];
    }
    for (i, &p) in data[40..40 + count].iter().enumerate() {
        out.add(i).write(colors[p as usize]);
    }
    out as *mut u8
}

/// W_GetTextureBGRA: a texture of the files that were loaded, as `xrs_wad_convert_texture`. The size is 0 if no file
/// has it, and stays as it is if its file is damaged.
///
/// # Safety
/// `name` is NUL-terminated, `width` and `height` are valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_wad_texture(pool: *mut c_void, name: *const c_char, width: *mut c_int, height: *mut c_int) -> *mut u8 {
    let name = clean_c(name);
    let Some((file, lump)) = (*addr_of_mut!(TEXTURE_WADS)).iter().find_map(|w| Some((w.file, w.lumps.get(name)?))) else {
        (*width, *height) = (0, 0);
        return null_mut();
    };
    let corrupt = || {
        Con_Printf(c"W_GetTexture: corrupt WAD3 file\n".as_ptr());
        null_mut()
    };
    if xrs_fs_seek(file, lump.filepos as i64, SEEK_SET) != 0 {
        return corrupt();
    }
    if lump.disksize == 0 {
        return null_mut();
    }
    if lump.disksize < 0 || lump.size < lump.disksize || lump.disksize as i64 > (*file).real_length - lump.filepos as i64 {
        return corrupt();
    }
    let mut data = vec![0u8; lump.disksize as usize];
    if xrs_fs_read(file, data.as_mut_ptr() as _, data.len()) != data.len() as i64 {
        return corrupt();
    }
    convert(pool, &data, &mut *width, &mut *height)
}
