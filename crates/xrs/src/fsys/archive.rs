// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2006 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/fs.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Reading the directory of a pk3 (zip) or pak file. Archives come from servers, so nothing in one is trusted:
//! all fields are read from slices, sizes are added in 64 bits.

use super::lookup::{build, Entry, MAX_FILES_IN_PACK};
use super::types::*;
use super::engine::{Con_DPrintf, Con_Printf};
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null_mut;

const ZIP_DATA_HEADER: [u8; 4] = *b"PK\x03\x04";
const ZIP_CDIR_HEADER: [u8; 4] = *b"PK\x01\x02";
const ZIP_END_HEADER: [u8; 4] = *b"PK\x05\x06";
const ZIP_MAX_COMMENTS_SIZE: i64 = 0xffff;
const ZIP_END_CDIR_SIZE: usize = 22;
const ZIP_CDIR_CHUNK_BASE_SIZE: usize = 46;
const ZIP_LOCAL_CHUNK_BASE_SIZE: usize = 30;

const PAK_ENTRY_SIZE: usize = 64;
const PAK_NAME_SIZE: usize = 56;

#[inline]
fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
#[inline]
fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// `len` bytes from the current position; None if the file ends before (or they don't fit in memory)
unsafe fn read_exact(fd: c_int, len: usize) -> Option<Vec<u8>> {
    let mut buf: Vec<u8> = Vec::new();
    buf.try_reserve_exact(len).ok()?;
    if xrs_fs_fd_read(fd, buf.as_mut_ptr() as _, len) != len as i64 {
        return None;
    }
    buf.set_len(len);
    Some(buf)
}

/// pk3_endOfCentralDir_t, what is needed of it
struct EndOfCentralDir {
    multivolume: bool,
    nbentries: u16,
    cdir_size: u32,
    cdir_offset: u32,
    /// how much is in front of the zip file (self-extracting archives); offsets in it don't count that
    prepended_garbage: i64,
}

/// PK3_GetEndOfCentralDir's parsing: the last end record in `tail`, the end of a file of `filesize` bytes.
/// None if there is none, Some(None) if it makes no sense.
fn parse_end(tail: &[u8], filesize: i64) -> Option<Option<EndOfCentralDir>> {
    let last = tail.len().checked_sub(ZIP_END_CDIR_SIZE)?;
    let start = (0..=last).rev().find(|&i| tail[i..i + 4] == ZIP_END_HEADER)?;
    let r = &tail[start..];
    let cdir_size = u32_at(r, 12);
    let cdir_offset = u32_at(r, 16);
    let prepended_garbage = filesize - (tail.len() - start) as i64 - cdir_offset as i64 - cdir_size as i64;
    // 32 bits as in the C; it can be negative
    let cdir_offset = (cdir_offset as i64 + prepended_garbage) as u32;
    if cdir_offset as i64 >= filesize || cdir_offset as i64 + cdir_size as i64 > filesize {
        return Some(None);
    }
    Some(Some(EndOfCentralDir { multivolume: u16_at(r, 4) != 0 || u16_at(r, 6) != 0, nbentries: u16_at(r, 10), cdir_size, cdir_offset, prepended_garbage }))
}

/// PK3_GetEndOfCentralDir
///
/// Also returns the end of the file as far as it was read for that. In a small archive the directory is in it.
unsafe fn end_of_central_dir(fd: c_int) -> Option<(EndOfCentralDir, Tail)> {
    let filesize = xrs_fs_fd_seek(fd, 0, SEEK_END);
    let tail = |len: i64| {
        xrs_fs_fd_seek(fd, filesize - len, SEEK_SET);
        read_exact(fd, len as usize)
    };
    if filesize < ZIP_END_CDIR_SIZE as i64 {
        return None;
    }
    // the record is followed by a comment of up to 64k, but hardly ever by a long one
    let max = filesize.min(ZIP_MAX_COMMENTS_SIZE + ZIP_END_CDIR_SIZE as i64);
    let short = max.min(16384);
    let mut bytes = tail(short)?;
    let mut end = parse_end(&bytes, filesize);
    if end.is_none() && short < max {
        bytes = tail(max)?;
        end = parse_end(&bytes, filesize);
    }
    let start = filesize - bytes.len() as i64;
    Some((end??, Tail { bytes, start }))
}

/// the end of a file
struct Tail {
    bytes: Vec<u8>,
    /// where in the file it starts
    start: i64,
}

impl Tail {
    /// the `len` bytes at `offset` of the file, if they are here
    fn get(&self, offset: u32, len: u32) -> Option<&[u8]> {
        let from = usize::try_from(offset as i64 - self.start).ok()?;
        self.bytes.get(from..from.checked_add(len as usize)?)
    }
}

/// PK3_BuildFileList's parsing: adds the directory's files to `entries` until one is broken (then false).
fn parse_central_dir(dir: &[u8], nbentries: u16, prepended_garbage: i64, entries: &mut Vec<Entry>) -> bool {
    let mut at = 0;
    for _ in 0..nbentries {
        // the record and all after it; after a skip past the end there is nothing
        let Some(r) = dir.get(at..).filter(|r| r.len() >= ZIP_CDIR_CHUNK_BASE_SIZE && r[..4] == ZIP_CDIR_HEADER) else {
            return false;
        };
        let mut namesize = u16_at(r, 28) as usize;
        // skip if encrypted (bit 0), patch data (bit 5), a directory (bit 4) or a volume (bit 3)
        if r[8] & 0x21 == 0 && r[38] & 0x18 == 0 {
            // the odd limit is the C's
            if r.len() - ZIP_CDIR_CHUNK_BASE_SIZE < namesize || namesize >= size_of::<PackFile>() {
                return false;
            }
            // WinZip doesn't set the directory attribute
            if r[ZIP_CDIR_CHUNK_BASE_SIZE + namesize - 1] != b'/' {
                // also counts for where the next record is, as in the C, which then doesn't find it
                namesize = namesize.min(MAX_QPATH - 1);
                let name = until_nul(&r[ZIP_CDIR_CHUNK_BASE_SIZE..ZIP_CDIR_CHUNK_BASE_SIZE + namesize]);
                let mut flags = if u16_at(r, 10) != 0 { PACKFILE_FLAG_DEFLATED } else { 0 };
                // made on Unix, VMS or BeOS: the attributes are a file mode, and this one is a link
                if matches!(r[5], 2 | 3 | 16) && u16_at(r, 40) & 0o120000 == 0o120000 {
                    flags |= PACKFILE_FLAG_SYMLINK;
                }
                entries.push(Entry {
                    name: at + ZIP_CDIR_CHUNK_BASE_SIZE,
                    name_len: name.len() as u8,
                    flags,
                    offset: (u32_at(r, 42) as i64 + prepended_garbage) as u32,
                    packsize: u32_at(r, 20),
                    realsize: u32_at(r, 24),
                });
            }
        }
        // the name, the extra field and the comment
        at += ZIP_CDIR_CHUNK_BASE_SIZE + namesize + u16_at(r, 30) as usize + u16_at(r, 32) as usize;
    }
    true
}

/// the files of a pak's directory
fn parse_pak_dir(dir: &[u8]) -> Vec<Entry> {
    dir.chunks_exact(PAK_ENTRY_SIZE)
        .enumerate()
        .map(|(i, r)| {
            let size = u32_at(r, PAK_NAME_SIZE + 4);
            Entry {
                name: i * PAK_ENTRY_SIZE,
                // the format wants a terminator; without one the last byte is lost
                name_len: until_nul(&r[..PAK_NAME_SIZE - 1]).len() as u8,
                flags: PACKFILE_FLAG_TRUEOFFS,
                offset: u32_at(r, PAK_NAME_SIZE),
                packsize: size,
                realsize: size,
            }
        })
        .collect()
}

unsafe fn new_pack(filename: *const c_char, fd: c_int) -> *mut Pack {
    let pack = xrs_fs_alloc(POOL_FS, size_of::<Pack>()) as *mut Pack;
    (*pack).ignorecase = true; // pak is sensitive in Quake 1 but insensitive in Quake 2
    (*pack).handle = fd;
    let name = CStr::from_ptr(filename).to_bytes();
    let len = name.len().min(MAX_OSPATH - 1);
    (&mut (*pack).filename)[..len].copy_from_slice(&name[..len]);
    pack
}

/// FS_LoadPackPK3FromFD, except that closing `fd` if it fails (null) is up to the caller
///
/// # Safety
/// `filename` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_loadpk3(filename: *const c_char, fd: c_int, silent: bool) -> *mut Pack {
    let Some((end, tail)) = end_of_central_dir(fd) else {
        if !silent {
            Con_Printf(c"%s is not a PK3 file\n".as_ptr(), filename);
        }
        return null_mut();
    };
    if end.multivolume {
        Con_Printf(c"%s is a multi-volume ZIP archive\n".as_ptr(), filename);
        return null_mut();
    }
    let pack = new_pack(filename, fd);
    let mut complete = false;
    let read;
    let mut dir = tail.get(end.cdir_offset, end.cdir_size);
    if dir.is_none() && xrs_fs_fd_seek(fd, end.cdir_offset as i64, SEEK_SET) != -1 {
        read = read_exact(fd, end.cdir_size as usize);
        dir = read.as_deref();
    }
    if let Some(dir) = dir {
        let mut entries = Vec::with_capacity((end.nbentries as usize).min(dir.len() / ZIP_CDIR_CHUNK_BASE_SIZE));
        complete = parse_central_dir(dir, end.nbentries, end.prepended_garbage, &mut entries);
        build(pack, dir, &entries, complete);
    }
    if !complete {
        Con_Printf(c"%s is not a valid PK3 file\n".as_ptr(), filename);
        xrs_fs_free(pack as _);
        return null_mut();
    }
    Con_DPrintf(c"Added packfile %s (%i files)\n".as_ptr(), filename, (*pack).numfiles);
    pack
}

/// FS_LoadPackPAK after opening the file; closing `fd` if it fails (null) is up to the caller
///
/// # Safety
/// `filename` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_loadpak(filename: *const c_char, fd: c_int) -> *mut Pack {
    let mut header = [0u8; 12];
    if xrs_fs_fd_read(fd, header.as_mut_ptr() as _, header.len()) != header.len() as i64 || header[..4] != *b"PACK" {
        Con_Printf(c"%s is not a packfile\n".as_ptr(), filename);
        return null_mut();
    }
    let (dirofs, dirlen) = (u32_at(&header, 4) as i32, u32_at(&header, 8) as i32);
    if dirlen % PAK_ENTRY_SIZE as i32 != 0 {
        Con_Printf(c"%s has an invalid directory size\n".as_ptr(), filename);
        return null_mut();
    }
    let numfiles = dirlen / PAK_ENTRY_SIZE as i32;
    if numfiles < 0 || numfiles > MAX_FILES_IN_PACK as i32 {
        Con_Printf(c"%s has %i files\n".as_ptr(), filename, numfiles);
        return null_mut();
    }
    // if that fails the directory is read from right behind the header, as in the C
    xrs_fs_fd_seek(fd, dirofs as i64, SEEK_SET);
    let Some(dir) = read_exact(fd, dirlen as usize) else {
        Con_Printf(c"%s is an incomplete PAK, not loading\n".as_ptr(), filename);
        return null_mut();
    };
    let pack = new_pack(filename, fd);
    build(pack, &dir, &parse_pak_dir(&dir), true);
    Con_DPrintf(c"Added packfile %s (%i files)\n".as_ptr(), filename, numfiles);
    pack
}

/// PK3_GetTrueFileOffset: makes the file's offset that of its data, not of the header in front
///
/// # Safety
/// `file` one of the files of `pack`.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_truefileoffset(file: *mut PackFile, pack: *const Pack) -> bool {
    let (file, pack) = (&mut *file, &*pack);
    if file.flags & PACKFILE_FLAG_TRUEOFFS != 0 {
        return true;
    }
    if xrs_fs_fd_seek(pack.handle, file.offset, SEEK_SET) == -1 {
        Con_Printf(c"Can't seek in package %s\n".as_ptr(), pack.filename.as_ptr());
        return false;
    }
    let mut header = [0u8; ZIP_LOCAL_CHUNK_BASE_SIZE];
    let count = xrs_fs_fd_read(pack.handle, header.as_mut_ptr() as _, header.len());
    if count != header.len() as i64 || header[..4] != ZIP_DATA_HEADER {
        Con_Printf(c"Can't retrieve file %s in package %s\n".as_ptr(), file.name.as_ptr(), pack.filename.as_ptr());
        return false;
    }
    // skip the name and the extra field, whose lengths are signed in the C
    file.offset += u16_at(&header, 26) as i16 as i64 + u16_at(&header, 28) as i16 as i64 + ZIP_LOCAL_CHUNK_BASE_SIZE as i64;
    file.flags |= PACKFILE_FLAG_TRUEOFFS;
    true
}
