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

//! Reading and seeking in open files: plain ones, stored and deflated ones in archives, and data in memory.
//! Exactly the C's calls and buffer states (writing, in C, relies on where they leave the file).

use super::types::*;
use super::engine::Con_Printf;
use core::ffi::{c_int, c_void};
use core::ptr::copy_nonoverlapping;

impl QFile {
    /// FS_Purge: forgets buffered data
    #[inline]
    pub(super) fn purge(&mut self) {
        self.buff_len = 0;
        self.buff_ind = 0;
        self.ungetc = EOF;
    }

    /// FS_Tell
    #[inline]
    fn tell(&self) -> i64 {
        self.position.wrapping_sub(self.buff_len).wrapping_add(self.buff_ind)
    }

    /// copies up to `size` buffered bytes to `out`, returns how many
    #[inline]
    unsafe fn take(&mut self, out: *mut u8, size: usize) -> usize {
        let rest = &self.buff[self.buff_ind as usize..self.buff_len as usize];
        let count = rest.len().min(size);
        copy_nonoverlapping(rest.as_ptr(), out, count);
        self.buff_ind += count as i64;
        count
    }

    /// seeks to the current position (a pipe can't, and needn't) and reads
    unsafe fn read_here(&mut self, out: *mut u8, count: i64) -> i64 {
        xrs_fs_fd_seek(self.handle, self.offset.wrapping_add(self.position), SEEK_SET);
        // negative if the length isn't known; the C passed that on as a huge size, which read() refuses
        if count < 0 {
            return -1;
        }
        xrs_fs_fd_read(self.handle, out as *mut c_void, count as usize)
    }

    /// a file that isn't compressed: large reads go straight to `out`, small ones through the buffer
    unsafe fn read_plain(&mut self, out: *mut u8, size: usize) -> usize {
        // not past the end of the file: in an archive the next one is there
        let left = self.real_length.wrapping_sub(self.position);
        if size > FILE_BUFF_SIZE / 2 {
            let nb = self.read_here(out, left.min(i64::try_from(size).unwrap_or(i64::MAX)));
            if nb <= 0 {
                return 0;
            }
            self.position += nb;
            self.purge();
            return nb as usize;
        }
        let buff = self.buff.as_mut_ptr();
        let nb = self.read_here(buff, left.min(FILE_BUFF_SIZE as i64));
        if nb <= 0 {
            return 0;
        }
        self.buff_len = nb;
        self.buff_ind = 0;
        self.position += nb;
        self.take(out, size)
    }

    /// Fills the input buffer if it is empty. None at the end of the file or if the data ends too early.
    unsafe fn refill(&mut self, ztk: *mut ZToolkit) -> Option<()> {
        if (*ztk).in_ind != (*ztk).in_len {
            return Some(());
        }
        if self.position == self.real_length {
            return None;
        }
        let count = (*ztk).comp_length.saturating_sub((*ztk).in_position).min(FILE_BUFF_SIZE);
        xrs_fs_fd_seek(self.handle, self.offset.wrapping_add((*ztk).in_position as i64), SEEK_SET);
        if xrs_fs_fd_read(self.handle, (&raw mut (*ztk).input) as _, count) != count as i64 {
            Con_Printf(c"FS_Read: unexpected end of file\n".as_ptr());
            return None;
        }
        (*ztk).in_ind = 0;
        (*ztk).in_len = count;
        (*ztk).in_position += count;
        Some(())
    }

    /// Inflates up to `size` bytes to `out`, returns how many. None if the data is broken, or if it has ended and
    /// nothing came: the C tried that again for ever if a file is said to be longer than it is.
    unsafe fn inflate(&mut self, ztk: *mut ZToolkit, out: *mut u8, size: usize) -> Option<usize> {
        let size = u32::try_from(size).unwrap_or(u32::MAX);
        (*ztk).zstream.next_in = ((&raw const (*ztk).input) as *const u8).add((*ztk).in_ind);
        (*ztk).zstream.avail_in = ((*ztk).in_len - (*ztk).in_ind) as u32;
        (*ztk).zstream.next_out = out;
        (*ztk).zstream.avail_out = size;
        let error = xrs_fs_inflate(self);
        if error != Z_OK && error != Z_STREAM_END {
            Con_Printf(c"FS_Read: Can't inflate file\n".as_ptr());
            return None;
        }
        let in_ind = (*ztk).in_len - (*ztk).zstream.avail_in as usize;
        let count = (size - (*ztk).zstream.avail_out) as usize;
        if error == Z_STREAM_END && count == 0 && in_ind == (*ztk).in_ind {
            return None;
        }
        (*ztk).in_ind = in_ind;
        Some(count)
    }

    unsafe fn read_deflated(&mut self, out: *mut u8, size: usize) -> usize {
        // stays a raw pointer: zlib changes the stream through its own during the calls
        let ztk = self.ztk;
        let mut done = 0;
        while done < size {
            if self.refill(ztk).is_none() {
                break;
            }
            let (to, left) = (out.add(done), size - done);
            // small reads through the buffer, large ones directly
            if left < FILE_BUFF_SIZE / 2 {
                let buff = self.buff.as_mut_ptr();
                let Some(count) = self.inflate(ztk, buff, FILE_BUFF_SIZE) else { break };
                self.buff_len = count as i64;
                self.buff_ind = 0;
                self.position += count as i64;
                done += self.take(to, left);
            } else {
                let Some(count) = self.inflate(ztk, to, left) else { break };
                self.position += count as i64;
                self.purge();
                done += count;
            }
        }
        done
    }

    /// FS_Read with a size that isn't 0
    unsafe fn read(&mut self, out: *mut u8, mut size: usize) -> i64 {
        let mut done = 0;
        if self.ungetc != EOF {
            *out = self.ungetc as u8;
            self.ungetc = EOF;
            size -= 1;
            done = 1;
        }
        if self.flags & QFILE_FLAG_DATA != 0 {
            // the character put back is overwritten and not counted, as in the C
            let left = usize::try_from(self.real_length - self.position).unwrap_or(0);
            let count = size.min(left);
            if count > 0 {
                copy_nonoverlapping(self.data.offset(self.position as isize), out, count);
            }
            self.position += count as i64;
            return count as i64;
        }
        if self.buff_ind < self.buff_len {
            // to the start as in the C: a character put back is overwritten, though counted
            let count = self.take(out, size);
            done += count;
            size -= count;
            if size == 0 {
                return done as i64;
            }
        }
        // the buffer is empty now
        done += if self.flags & QFILE_FLAG_DEFLATED == 0 { self.read_plain(out.add(done), size) } else { self.read_deflated(out.add(done), size) };
        done as i64
    }
}

/// FS_Read: up to `size` bytes to `buffer`, returns how many
///
/// # Safety
/// `file` open, `buffer` null or valid for `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_read(file: *mut QFile, buffer: *mut c_void, size: usize) -> i64 {
    if size == 0 || buffer.is_null() {
        return 0;
    }
    (*file).read(buffer as *mut u8, size)
}

/// FS_Getc: the next byte, or EOF
///
/// # Safety
/// `file` open.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_getc(file: *mut QFile) -> c_int {
    let f = &mut *file;
    // the usual case; for the others the C's detour
    if f.ungetc == EOF && f.buff_ind < f.buff_len && f.flags & QFILE_FLAG_DATA == 0 {
        let c = f.buff[f.buff_ind as usize];
        f.buff_ind += 1;
        return c as c_int;
    }
    let mut c = 0u8;
    if f.read(&mut c, 1) != 1 {
        return EOF;
    }
    c as c_int
}

/// FS_Seek: 0, or -1 if there is no such place
///
/// # Safety
/// `file` open.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_seek(file: *mut QFile, offset: i64, whence: c_int) -> c_int {
    let f = &mut *file;
    let offset = match whence {
        SEEK_CUR => offset.wrapping_add(f.tell()),
        SEEK_SET => offset,
        SEEK_END => offset.wrapping_add(f.real_length),
        _ => return -1,
    };
    if offset < 0 || offset > f.real_length {
        return -1;
    }
    if f.flags & QFILE_FLAG_DATA != 0 {
        f.position = offset;
        return 0;
    }
    // is it in the buffer?
    if f.position - f.buff_len <= offset && offset <= f.position {
        f.buff_ind = offset + f.buff_len - f.position;
        return 0;
    }
    f.purge();

    if f.flags & QFILE_FLAG_DEFLATED == 0 {
        if xrs_fs_fd_seek(f.handle, f.offset.wrapping_add(offset), SEEK_SET) == -1 {
            return -1;
        }
        f.position = offset;
        return 0;
    }

    // Compressed data only goes forward: to go back, start again.
    if offset <= f.position {
        let ztk = f.ztk;
        (*ztk).in_ind = 0;
        (*ztk).in_len = 0;
        (*ztk).in_position = 0;
        f.position = 0;
        if xrs_fs_fd_seek(f.handle, f.offset, SEEK_SET) == -1 {
            Con_Printf(c"IMPOSSIBLE: couldn't seek in already opened pk3 file.\n".as_ptr());
        }
        (*ztk).zstream.next_in = (&raw const (*ztk).input) as *const u8;
        (*ztk).zstream.avail_in = 0;
        xrs_fs_inflatereset(file);
    }
    // Then read and drop what is in front of the place. The size matters: twice the file's buffer as in the C, so
    // the steps, and with them what is left in the buffer, are the same.
    let mut scratch = [0u8; 2 * FILE_BUFF_SIZE];
    let f = &mut *file;
    while offset > f.tell() {
        let count = (offset - f.tell()).min(scratch.len() as i64);
        if f.read(scratch.as_mut_ptr(), count as usize) != count {
            return -1;
        }
    }
    0
}
