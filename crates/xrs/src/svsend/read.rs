// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_user.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Messages from a client

use super::connect::{close_download, drop_client};
use super::edict::{execute_for, global, prog};
use super::engine::*;
use super::moves;
use super::num::*;
use super::*;
use crate::msg::crc::xrs_crc_block;
use crate::msg::read::xrs_msg_read_string;
use core::ffi::{c_char, CStr};

const CLC_NOP: c_int = 1;
const CLC_DISCONNECT: c_int = 2;
const CLC_MOVE: c_int = 3;
const CLC_STRINGCMD: c_int = 4;
const CLC_ACKFRAME: c_int = 50;
const CLC_ACKDOWNLOADDATA: c_int = 51;

const SEEK_SET: c_int = 0;
/// cmd_source_t
const SRC_CLIENT: core::ffi::c_uint = 0;

/// The text of the message, in sv_readstring: where it is, and its length
unsafe fn read_string() -> (*mut c_char, usize) {
    let s = (&raw mut sv_readstring).cast::<c_char>();
    (s, xrs_msg_read_string(&raw mut sv_message, s, READSTRING))
}

/// clc_stringcmd: a console command, for the QuakeC or the engine
unsafe fn string_command() {
    // the client has loaded the map
    if (*host()).sendsignon == 2 {
        (*host()).sendsignon = 0;
    }
    let (s, len) = read_string();
    let text = core::slice::from_raw_parts_mut(s.cast::<u8>(), len);
    let newline = |b: &u8| matches!(b, b'\n' | b'\r');
    // One command only. Newlines may end it, but nothing may follow them.
    if let Some(end) = text.iter().position(newline) {
        if !text[end..].iter().all(newline) {
            Con_Printf(c"Received invalid stringcmd from %s\n".as_ptr(), (&raw const (*host()).name).cast::<c_char>());
            if developer.integer > 0 {
                Com_HexDumpToConsole(s.cast(), len as c_int);
            }
            return;
        }
        text[end] = 0;
    }

    let starts = |word: &[u8]| text.len() >= word.len() && text[..word.len()].eq_ignore_ascii_case(word);
    let parse = (*prog()).funcoffsets.SV_ParseClientCommand;
    if parse == 0 || starts(b"spawn") || starts(b"begin") || starts(b"prespawn") {
        // (`len` is still that with the newlines, as in the C)
        Cmd_ExecuteString(cmd_serverfromclient, s, len, SRC_CLIENT, true);
        return;
    }
    let size = (*prog()).tempstringsbuf.cursize;
    let num = PRVM_SetTempString(prog(), s, len);
    *global::at::<c_int>(global::PARM0) = num;
    execute_for((*host()).edict.num(), parse, c"QC function SV_ParseClientCommand is missing");
    (*prog()).tempstringsbuf.cursize = size;
}

/// clc_ackdownloaddata: the client has got the part at `start`, or it has got a later one
unsafe fn download_answer(start: c_int, size: c_int) {
    let client = host();
    let file = (*client).download_file;
    if file.is_null() || !(*client).download_started {
        return;
    }
    if (*client).download_expectedposition != start {
        // a part was lost: again from there
        FS_Seek(file, (*client).download_expectedposition as i64, SEEK_SET);
        return;
    }
    (*client).download_expectedposition = start.wrapping_add(size);
    let filesize = FS_FileSize(file);
    if ((*client).download_expectedposition as i64) < filesize {
        return;
    }
    // Complete. The checksum is made only now, so that starting many downloads costs the server nothing.
    let bytes = filesize as c_int as usize;
    FS_Seek(file, 0, SEEK_SET);
    let data = _Mem_Alloc(tempmempool, core::ptr::null_mut(), bytes, 16, c"svsend".as_ptr(), 0);
    FS_Read(file, data, bytes);
    let crc = xrs_crc_block(data.cast(), if data.is_null() { 0 } else { bytes });
    free(data);
    let name = (&raw const (*client).download_name).cast::<c_char>();
    SV_ClientCommands(c"\ncl_downloadfinished %i %i %s\n".as_ptr(), filesize as c_int, crc as c_int, name);
    Con_DPrintf(c"Download of %s by %s has finished\n".as_ptr(), name, (&raw const (*client).name).cast::<c_char>());
    close_download();
}

/// SV_FrameLost: false if there was no such frame yet
unsafe fn frame_lost(framenum: c_int) -> bool {
    let database = (*host()).entitydatabase5;
    if database.is_null() || framenum > (*database).latestframenum {
        return false;
    }
    EntityFrame5_LostFrame(database, framenum);
    EntityFrameCSQC_LostFrame(host(), framenum);
    true
}

/// SV_FrameAck
unsafe fn frame_arrived(framenum: c_int) {
    let client = host();
    if !(*client).entitydatabase.is_null() {
        EntityFrame_AckFrame((*client).entitydatabase, framenum);
    } else if !(*client).entitydatabase4.is_null() {
        EntityFrame4_AckFrame((*client).entitydatabase4, framenum, 1);
    } else if !(*client).entitydatabase5.is_null() {
        EntityFrame5_AckFrame((*client).entitydatabase5, framenum);
    }
}

/// clc_ackframe: the client has got an entity frame; those before it that it didn't tell about are lost
unsafe fn frame_answer(msg: In) {
    if msg.bad() {
        moves::badread(1143);
    }
    let framenum = msg.long();
    if msg.bad() {
        moves::badread(1145);
    }
    if developer_networkentities.integer >= 10 {
        Con_Printf(c"recv clc_ackframe %i\n".as_ptr(), framenum);
    }
    let client = host();
    // (one from the last map comes before begin)
    if (*client).begun && (*client).latestframenum < framenum {
        let mut lost = (*client).latestframenum + 1;
        while lost < framenum && frame_lost(lost) {
            lost += 1;
        }
        frame_arrived(framenum);
        (*client).latestframenum = framenum;
    }
}

unsafe fn drop(leaving: bool, reason: &CStr) {
    drop_client(leaving, reason.as_ptr());
}

/// SV_ReadClientMessage: all of sv_message, from host_client
///
/// # Safety
/// A server is running, host_client is a client with a connection.
#[no_mangle]
pub unsafe extern "C" fn xrs_svsend_readmessage() {
    let msg = In(&raw mut sv_message);
    if sv_autodemo_perclient.integer >= 2 {
        SV_WriteDemoMessage(host(), &raw mut (*(*host()).netconnection).message, true);
    }
    sv_numreadmoves = 0;
    loop {
        if !(*host()).active {
            // a command caused an error
            return drop(false, c"Connection closing");
        }
        if msg.bad() {
            Con_Print(c"SV_ReadClientMessage: badread\n".as_ptr());
            return drop(false, c"An internal server error occurred");
        }
        match msg.byte() {
            // the end. (It sets badread, which nobody looks at any more.)
            -1 => return moves::execute(),
            CLC_NOP => {}
            CLC_STRINGCMD => string_command(),
            CLC_DISCONNECT => {
                // (the C takes the client's text for a format string)
                if sv.protocol == PROTOCOL_DARKPLACES8 {
                    let (s, len) = read_string();
                    // SV_DropClient has room for this many
                    *s.add(len.min(511)) = 0;
                    drop_client(true, s);
                } else {
                    drop(true, c"Disconnect by user");
                }
                return;
            }
            CLC_MOVE => moves::read(msg),
            CLC_ACKDOWNLOADDATA => {
                let start = msg.long();
                let size = msg.short() as c_int;
                download_answer(start, size);
            }
            CLC_ACKFRAME => frame_answer(msg),
            other => {
                Con_Printf(c"SV_ReadClientMessage: unknown command char %i (at offset 0x%x)\n".as_ptr(), other, sv_message.readcount);
                if developer_networking.integer != 0 {
                    Com_HexDumpToConsole(sv_message.data, sv_message.cursize);
                }
                return drop(false, c"Unknown message sent to the server");
            }
        }
    }
}
