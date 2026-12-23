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

//! CL_ParseServerMessage: one message, command by command, until its end. A command has no length, so after one that
//! isn't known the rest of the message is lost, and the connection with it.

use super::engine::*;
use super::env::*;
use super::{clientdata, nq, qw};
use crate::netchan::text::Print;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::null;

/// svc_strings: the commands' names, for the log
pub const SVC: [&CStr; 63] = [
    c"svc_bad", c"svc_nop", c"svc_disconnect", c"svc_updatestat", c"svc_version", c"svc_setview", c"svc_sound",
    c"svc_time", c"svc_print", c"svc_stufftext", c"svc_setangle", c"svc_serverinfo", c"svc_lightstyle",
    c"svc_updatename", c"svc_updatefrags", c"svc_clientdata", c"svc_stopsound", c"svc_updatecolors", c"svc_particle",
    c"svc_damage", c"svc_spawnstatic", c"OBSOLETE svc_spawnbinary", c"svc_spawnbaseline", c"svc_temp_entity",
    c"svc_setpause", c"svc_signonnum", c"svc_centerprint", c"svc_killedmonster", c"svc_foundsecret",
    c"svc_spawnstaticsound", c"svc_intermission", c"svc_finale", c"svc_cdtrack", c"svc_sellscreen", c"svc_cutscene",
    c"svc_showlmp", c"svc_hidelmp", c"svc_skybox", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"",
    c"svc_downloaddata", c"svc_updatestatubyte", c"svc_effect", c"svc_effect2", c"svc_sound2", c"svc_spawnbaseline2",
    c"svc_spawnstatic2", c"svc_entities", c"svc_csqcentities", c"svc_spawnstaticsound2", c"svc_trailparticles",
    c"svc_pointparticles", c"svc_pointparticles1",
];

/// qw_svc_strings: the commands' names, for the log
pub const QW_SVC: [&CStr; 54] = [
    c"qw_svc_bad", c"qw_svc_nop", c"qw_svc_disconnect", c"qw_svc_updatestat", c"", c"qw_svc_setview", c"qw_svc_sound",
    c"", c"qw_svc_print", c"qw_svc_stufftext", c"qw_svc_setangle", c"qw_svc_serverdata", c"qw_svc_lightstyle", c"",
    c"qw_svc_updatefrags", c"", c"qw_svc_stopsound", c"", c"", c"qw_svc_damage", c"qw_svc_spawnstatic", c"",
    c"qw_svc_spawnbaseline", c"qw_svc_temp_entity", c"qw_svc_setpause", c"", c"qw_svc_centerprint",
    c"qw_svc_killedmonster", c"qw_svc_foundsecret", c"qw_svc_spawnstaticsound", c"qw_svc_intermission",
    c"qw_svc_finale", c"qw_svc_cdtrack", c"qw_svc_sellscreen", c"qw_svc_smallkick", c"qw_svc_bigkick",
    c"qw_svc_updateping", c"qw_svc_updateentertime", c"qw_svc_updatestatlong", c"qw_svc_muzzleflash",
    c"qw_svc_updateuserinfo", c"qw_svc_download", c"qw_svc_playerinfo", c"qw_svc_nails", c"qw_svc_chokecount",
    c"qw_svc_modellist", c"qw_svc_soundlist", c"qw_svc_packetentities", c"qw_svc_deltapacketentities",
    c"qw_svc_maxspeed", c"qw_svc_entgravity", c"qw_svc_setinfo", c"qw_svc_serverinfo", c"qw_svc_updatepl",
];

/// The commands of this message so far: the last 32 go to the console if one makes no sense
pub struct Log {
    names: &'static [&'static CStr],
    commands: [u8; 32],
    count: usize,
}

impl Log {
    pub fn new(names: &'static [&'static CStr]) -> Self {
        Log { names, commands: [0; 32], count: 0 }
    }

    #[inline]
    pub fn add(&mut self, command: c_int) {
        self.commands[self.count % 32] = command as u8;
        self.count += 1;
    }

    fn name(&self, command: c_int) -> Option<&'static CStr> {
        self.names.get(command as usize).copied()
    }

    /// Prints the log and ends the connection.
    ///
    /// # Safety
    /// Host_Error can leave here, see clparse.rs.
    #[cold]
    pub unsafe fn illegible(&self) -> ! {
        // 32 times a number, a name of less than 30 characters and 2 more: always fits
        let mut description = [0u8; 2048];
        let mut p = Print::new(&mut description);
        p.put(b"packet dump: ");
        for i in self.count.saturating_sub(32)..self.count {
            let command = self.commands[i % 32] as c_int;
            // the high bit: an update of an entity (never for QuakeWorld, which stops before this)
            let name = if command >= 128 { c"entity" } else { self.name(command).unwrap_or(c"<unknown>") };
            p.int(command as i64, 3).put(b":").put(name.to_bytes()).put(b" ");
        }
        let len = p.finish() as usize;
        description[len - 1] = b'\n';
        Con_Print(description.as_ptr() as *const c_char);
        Host_Error(c"CL_ParseServerMessage: Illegible server message".as_ptr())
    }

    /// cl_shownet 2: a line for each command
    ///
    /// # Safety
    /// `e` is the C's table (see `Env`).
    #[inline]
    pub unsafe fn show(&self, e: &Env, command: c_int) {
        if (*e.cl_shownet).integer == 2 {
            let name = if command >= 128 { Some(c"fast update") } else { self.name(command) };
            show(e, name, command);
        }
    }

    /// # Safety
    /// `e` is the C's table (see `Env`).
    pub unsafe fn show_end(&self, e: &Env) {
        if (*e.cl_shownet).integer == 2 {
            show(e, Some(c"END OF MESSAGE"), -1);
        }
    }
}

#[cold]
unsafe fn show(e: &Env, name: Option<&CStr>, command: c_int) {
    Con_Printf(c"%3i:%s(%i)\n".as_ptr(), (*e.message).readcount - 1, name.map_or(null(), CStr::as_ptr), command);
}

/// CL_ParseServerMessage
///
/// # Safety
/// `e` is the C's table (see `Env`), and its message is ready to be read.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_parse_message(e: *const Env) {
    let e = &*e;
    (*e.cl).last_received_message = *e.realtime as f32;
    CL_KeepaliveMessage(false);
    match (*e.cl_shownet).integer {
        1 => Con_Printf(c"%f %i\n".as_ptr(), *e.realtime, (*e.message).cursize),
        2 => Con_Print(c"------------------\n".as_ptr()),
        _ => {}
    }
    // until the end: an error in between prints the message
    *e.parsingerror = 1;
    if e.protocol() == QUAKEWORLD {
        qw::message(e);
    } else {
        nq::message(e);
    }
    if *e.signon == SIGNONS {
        clientdata::update_items(e);
    }
    EntityFrameQuake_ISeeDeadEntities();
    CL_UpdateMoveVars();
    *e.parsingerror = 0;
    // Not before parsing, so that svc_serverinfo can begin a demo (cl_autodemo) that has this message in it.
    if *e.demorecording {
        CL_WriteDemoMessage(e.message);
    }
}

// Commands that both protocol families have, under numbers of their own

/// svc_setangle
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn setangle(e: &Env) {
    let angles = [e.angle(), e.angle(), e.angle()];
    let cl = &mut *e.cl;
    cl.viewangles = angles;
    if !*e.demoplayback {
        cl.fixangle[0] = true;
        cl.mviewangles[0] = angles;
        // disable interpolation if this is new
        if !cl.fixangle[1] {
            cl.mviewangles[1] = angles;
        }
    }
}

/// svc_lightstyle
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn lightstyle(e: &Env) {
    let i = e.byte();
    if i < 0 || i >= (*e.cl).max_lightstyle {
        return Con_Printf(c"svc_lightstyle: invalid lightstyle index %i".as_ptr(), i);
    }
    let map = e.string();
    let style = (*e.cl).lightstyle.add(i as usize);
    (*style).length = strlcpy(&raw mut (*style).map as *mut c_char, (*style).map.len(), map, c"CL_ParseServerMessage") as c_int;
}

/// svc_stopsound
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn stopsound(e: &Env) {
    let i = e.ushort();
    S_StopSound(i >> 3, i & 7);
}

/// svc_setpause
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn setpause(e: &Env) {
    (*e.cl).paused = e.byte() != 0;
    if (*e.cl).paused && (*e.snd_cdautopause).integer != 0 {
        CDAudio_Pause();
    } else if (*e.bgmvolume).value > 0.0 {
        CDAudio_Resume();
    }
    S_PauseGameSounds((*e.cl).paused);
}

/// Plays cl.cdtrack, or in a demo the one it was recorded with
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn cdtrack(e: &Env) {
    let forced = (*e.demoplayback || *e.demorecording) && *e.forcetrack != -1;
    let track = if forced { *e.forcetrack } else { (*e.cl).cdtrack };
    CDAudio_Play(track & 255, true);
}

/// cl.intermission changes
///
/// # Safety
/// `e` is the C's table (see `Env`).
pub unsafe fn intermission(e: &Env, kind: c_int) {
    let cl = &mut *e.cl;
    if cl.intermission == 0 {
        cl.completed_time = cl.time;
    }
    cl.intermission = kind;
}

/// svc_updatestat and its variants: which stat
///
/// # Safety
/// `e` is the C's table (see `Env`).
#[inline]
pub unsafe fn stat(e: &Env, error: &CStr) -> usize {
    let i = e.byte();
    if !(0..MAX_CL_STATS).contains(&i) {
        Host_Error(error.as_ptr(), i);
    }
    i as usize
}

/// A disconnect: the next demo of the loop, or the end. `reason` may come from the server.
///
/// # Safety
/// `e` is the C's table (see `Env`); `reason` is called at most once and gives a NUL-terminated text.
pub unsafe fn disconnect(e: &Env, reason: impl FnOnce() -> *const c_char) {
    if *e.demonum != -1 {
        CL_NextDemo();
    } else {
        // (the C used the server's text as the format)
        CL_DisconnectEx(true, c"%s".as_ptr(), reason());
    }
}
