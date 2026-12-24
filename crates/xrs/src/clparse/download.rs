// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_parse.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Files from the server: svc_downloaddata (DarkPlaces) and qw_svc_download (QuakeWorld), and the end of a download.

use super::engine::*;
use super::env::*;
use super::qwlists;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null_mut;

/// largest file, as cl_downloadbegin allows
const MAX_SIZE: i64 = 1 << 30;

/// Tells the server something over the reliable stream
///
/// # Safety
/// `text` is NUL-terminated. Nothing happens without a connection.
pub unsafe fn tell(e: &Env, text: *const c_char) {
    if let Some(connection) = (*e.netcon).as_mut() {
        MSG_WriteByte(&mut connection.message, STRINGCMD);
        MSG_WriteString(&mut connection.message, text);
    }
}

/// `tell` with a format, cut to 1023 bytes as va() did
macro_rules! tell_f {
    ($e:expr, $format:literal $(, $arg:expr)*) => {{
        let mut text = core::mem::MaybeUninit::<[core::ffi::c_char; 1024]>::uninit();
        let text = text.as_mut_ptr() as *mut core::ffi::c_char;
        $crate::clparse::engine::dpsnprintf(text, 1024, $format.as_ptr() $(, $arg)*);
        $crate::clparse::download::tell($e, text);
    }};
}
pub(crate) use tell_f;

unsafe fn corrupt() -> ! {
    Host_Error(c"corrupt download message\n".as_ptr())
}

/// QW_CL_ParseDownload: the next piece of the file, in order
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn quakeworld(e: &Env) {
    let size = e.short();
    let percent = e.byte();
    let message = e.message;
    // skip it in a demo
    if (*e.netcon).is_null() {
        if size > 0 {
            (*message).readcount += size;
        }
        return;
    }
    if size == -1 {
        Con_Printf(c"File not found.\n".as_ptr());
        return qwlists::request_next(e);
    }
    // The C took other negative sizes for more than 32767 bytes here, and for "all of memory" when copying.
    if size < 0 || (*message).readcount + size > (*message).cursize {
        corrupt();
    }
    let d = e.download;
    // make sure the buffer is big enough for this piece
    let needed = (*d).cursize as i64 + size as i64;
    if (*d).memory.is_null() || ((*d).maxsize as i64) < needed {
        // Nobody asked for a file, or it gets too large: the C doubled 0, or beyond an int, for ever.
        if needed > MAX_SIZE || needed > 0 && (*d).maxsize <= 0 {
            corrupt();
        }
        while ((*d).maxsize as i64) < needed {
            (*d).maxsize *= 2;
        }
        let old = (*d).memory;
        (*d).memory = xrs_clcb_alloc(false, (*d).maxsize as usize) as *mut u8;
        if !old.is_null() {
            (*d).memory.copy_from_nonoverlapping(old, (*d).cursize as usize);
            xrs_clcb_free(old as *mut _);
        }
    }
    let to = (*d).memory.add((*d).cursize as usize);
    to.copy_from_nonoverlapping((*message).data.add((*message).readcount as usize), size as usize);
    (*message).readcount += size;
    (*d).cursize += size;
    (*d).speedcount = (*d).speedcount.wrapping_add(size);
    (*d).percent = percent;
    if percent != 100 {
        tell(e, c"nextdl".as_ptr());
    } else {
        Con_Printf(c"Downloaded \"%s\"\n".as_ptr(), &raw const (*d).name);
        FS_WriteFile(&raw const (*d).name as *const c_char, (*d).memory as *const _, (*d).cursize as i64);
        (*d).percent = 0;
        // the next file, or join the game
        qwlists::request_next(e);
    }
}

/// CL_ParseDownload: a piece of the file at any place in it. It is acknowledged in the next input packet.
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn data(e: &Env) {
    let start = e.long();
    let size = e.ushort();
    if let Some(ack) = (*e.acks).iter_mut().find(|a| a.start == 0 && a.size == 0) {
        *ack = DownloadAck { start, size };
    }
    let d = e.download;
    let message = &mut *e.message;
    let from = message.readcount;
    // MSG_ReadBytes: what is there, and nothing after a bad read
    let got = if message.badread { 0 } else { size.min((message.cursize - from).max(0)) };
    message.readcount += got;
    if got < size {
        message.badread = true;
    }
    if (*d).name[0] == 0 {
        if size > 0 {
            Con_Printf(c"CL_ParseDownload: received %i bytes with no download active\n".as_ptr(), size);
        }
        return;
    }
    // An empty file has no memory, and that is fine. (Otherwise: a QuakeWorld download has a name before its first piece
    // arrives, and the C wrote to null.)
    if start < 0 || start > (*d).maxsize || size > (*d).maxsize - start || size > 0 && (*d).memory.is_null() {
        corrupt();
    }
    if size > 0 {
        let to = core::slice::from_raw_parts_mut((*d).memory.add(start as usize), size as usize);
        let (there, missing) = to.split_at_mut(got as usize);
        if got > 0 {
            there.copy_from_slice(core::slice::from_raw_parts(message.data.add(from as usize), got as usize));
        }
        // a message that ends too early: zeros (the C put pieces of older messages there), and an error right after this
        missing.fill(0);
    }
    let end = start + size;
    (*d).cursize = end;
    // (an empty file: 0 / 0, which became 0)
    (*d).percent = if (*d).maxsize > 0 { bound(0, (end as f64 * 100.0 / (*d).maxsize as f64).floor() as c_int, 100) } else { 0 };
    (*d).speedcount = (*d).speedcount.wrapping_add(size);
}

/// CL_StopDownload: checks a finished file against the size and CRC the server names and saves it. With a size of 0 it
/// is given up. Only csprogs.dat, or a file that we have in another version, gets a name in dlcache/; in Nexuiz and
/// Xonotic every file does, so that a server can't put anything elsewhere.
///
/// # Safety
/// `e` is the C's table (see `Env`).
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_stop_download(e: *const Env, size: c_int, crc_wanted: c_int, only_dlcache: bool) {
    let e = &*e;
    let d = e.download;
    if !(*d).memory.is_null() && (*d).cursize == size && crc((*d).memory, (*d).cursize) == crc_wanted {
        if (*d).deflate {
            inflate(d);
        }
        if (*d).memory.is_null() {
            Con_Printf(c"Download \"%s\" is corrupt (see above!)\n".as_ptr(), &raw const (*d).name);
        } else {
            save(e, only_dlcache);
        }
    } else if !(*d).memory.is_null() && size != 0 {
        let is = crc((*d).memory, (*d).cursize);
        Con_Printf(c"Download \"%s\" is corrupt (%i bytes, %i CRC, should be %i bytes, %i CRC), discarding\n".as_ptr(), &raw const (*d).name, size, crc_wanted, (*d).cursize, is);
        xrs_clcb_begin_downloads(true);
    }
    if !(*d).memory.is_null() {
        xrs_clcb_free((*d).memory as *mut _);
    }
    (*d).memory = null_mut();
    (*d).name[0] = 0;
    (*d).maxsize = 0;
    (*d).cursize = 0;
    (*d).percent = 0;
}

/// Unpacks the file in memory; without memory afterwards if that failed
unsafe fn inflate(d: *mut Download) {
    let mut size = 0usize;
    let out = xrs_clcb_inflate((*d).memory, (*d).cursize as usize, &mut size);
    xrs_clcb_free((*d).memory as *mut _);
    (*d).memory = out;
    if out.is_null() {
        (*d).cursize = 0;
        return Con_Printf(c"Cannot inflate download, possibly corrupt or zlib not present\n".as_ptr());
    }
    let saved = 100.0 - 100.0 * ((*d).cursize as f32 / size as f32) as f64;
    Con_Printf(c"Inflated download: new size: %u (%g%%)\n".as_ptr(), size as core::ffi::c_uint, saved);
    (*d).cursize = size as c_int;
}

unsafe fn save(e: &Env, only_dlcache: bool) {
    let d = e.download;
    let filename = &raw const (*d).name as *const c_char;
    let (memory, size) = ((*d).memory, (*d).cursize);
    let new = crc(memory, size);
    let is_csprogs = || CStr::from_ptr(filename) == CStr::from_ptr((*e.csqc_progname).string);
    let mut have_size = 0usize;
    let have = FS_CRCFile(filename, &mut have_size);
    if have_size == 0 && !only_dlcache && !is_csprogs() {
        // we don't have it
        Con_Printf(c"Downloaded \"%s\" (%i bytes, %i CRC)\n".as_ptr(), filename, size, new);
        FS_WriteFile(filename, memory as *const _, size as i64);
        let extension = CStr::from_ptr(FS_FileExtension(filename)).to_bytes();
        if [b"pak", b"pk3", b"dpk"].iter().any(|x| extension.eq_ignore_ascii_case(*x)) {
            FS_Rescan();
        }
        return;
    }
    if have_size as c_int == size && have == new {
        return;
    }
    // another version of the file: under a name of its own, unless that is there too
    let mut name = [0 as c_char; 2 * MAX_QPATH];
    dpsnprintf(name.as_mut_ptr(), name.len(), c"dlcache/%s.%i.%i".as_ptr(), filename, size, new);
    if !FS_FileExists(name.as_ptr()).is_null() {
        return;
    }
    Con_Printf(c"Downloaded \"%s\" (%i bytes, %i CRC)\n".as_ptr(), name.as_ptr(), size, new);
    FS_WriteFile(name.as_ptr(), memory as *const _, size as i64);
    if is_csprogs() {
        // so that it needn't be read back
        if !(*e.csprogsdata).is_null() {
            xrs_clcb_free(*e.csprogsdata as *mut _);
        }
        *e.csprogsdata = xrs_clcb_alloc(false, size as usize) as *mut u8;
        (*e.csprogsdata).copy_from_nonoverlapping(memory, size as usize);
        *e.csprogsdatasize = size as i64;
        Con_DPrintf(c"Buffered \"%s\"\n".as_ptr(), name.as_ptr());
    }
}
