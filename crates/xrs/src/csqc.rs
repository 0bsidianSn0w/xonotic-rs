// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/csprogs.c of DarkPlaces; the original copyright and licence above
// carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the engine tells the client's QuakeC program (CSQC) and asks of it: events, input, the view and the HUD, text from
//! the server, its entities, the globals it starts with. Reading its entities from a message and the globals set for
//! each frame are in clvm/entities.rs, drawing the entities in clvm/scene.rs.
//!
//! prog->error_cmd and errors in QuakeC leave by longjmp: nothing here holds anything to drop over a call.
//!
//! What stays in C (csprogs.c): finding the csprogs.dat to load and setting up the program (CL_VM_Init), the tables of
//! required fields and globals, and copying the view (r_refdef.view) around CSQC_UpdateView.

use crate::matrix::Matrix4x4;
use crate::msg::{buffer, write};
use crate::qcvm::*;
use crate::sys::{client_state_t, cvar_s, entity_render_t, matrix4x4_t, model_t, mplane_t, prvm_edict_t, sizebuf_t};
use core::ffi::{c_char, c_int, c_ulong, c_void, CStr};
use core::ptr::null_mut;

const PARM6: usize = 22;
const PARM7: usize = 25;
/// what cl.csqc_printtextbuf holds
const MAX_INPUTLINE: usize = 16384;
const CF_READONLY: u32 = 1 << 6;
const STAT_HEALTH: usize = 0;
const KEY_GAME: c_int = 0;
const KEY_MENU: c_int = 2;
const GAME_DEATHMATCH: c_int = 1;
const GAME_COOP: c_int = 0;
const PROTOCOL_QUAKEWORLD: c_int = 12;
const SOLID_BSP: f32 = 4.0;
const PRVM_OP_STATE: u32 = 1;
const SVC_STUFFTEXT: u8 = 9;
const SVC_DOWNLOADDATA: u8 = 50;

/// xrs_csqc_env_t of csprogs.c
#[repr(C)]
pub struct Env {
    /// CLVM_prog
    pub prog: *mut Prog,
    pub cl: *mut client_state_t,
    /// cl_message
    pub message: *mut sizebuf_t,
    /// vid.mode.width, vid.mode.height
    pub vid_width: *const c_int,
    pub vid_height: *const c_int,
    pub vid_conwidth: *const cvar_s,
    pub vid_conheight: *const cvar_s,
    pub lowres: *const cvar_s,
    pub deathscoreboard: *const cvar_s,
    /// csqc_progcrc, csqc_progsize
    pub progcrc: *mut cvar_s,
    pub progsize: *mut cvar_s,
    pub key_dest: *const c_int,
    pub showscores: *const bool,
    pub gamename: *const *const c_char,
    pub realtime: *const f64,

    pub set_tempstring: unsafe extern "C" fn(*mut Prog, *const c_char, usize) -> c_int,
    pub set_enginestring: unsafe extern "C" fn(*mut Prog, *const c_char) -> c_int,
    pub snprintf: unsafe extern "C" fn(*mut c_char, usize, *const c_char, ...) -> c_int,
    pub print: unsafe extern "C" fn(*const c_char),
    pub printf: unsafe extern "C" fn(*const c_char, ...),
    pub collect_garbage: unsafe extern "C" fn(*mut Prog),
    /// PRVM_EDICT_NUM_ERROR: does not return
    pub edict_error: unsafe extern "C" fn(*mut Prog, u32, *const c_char, c_int) -> u32,
    pub clear_trace_globals: unsafe extern "C" fn(*mut Prog),
    /// CSQC_SetGlobals
    pub set_globals: unsafe extern "C" fn(f64),
    /// Cmd_ExecuteString and Cbuf_AddText of cmd_local
    pub execute_string: unsafe extern "C" fn(*const c_char, usize),
    pub add_command: unsafe extern "C" fn(*const c_char),
    pub center_print: unsafe extern "C" fn(*const c_char),
    /// Sbar_DeathmatchOverlay
    pub scoreboard: unsafe extern "C" fn(),
    /// CL_LinkEdict, World_UnlinkEdict
    pub link_edict: unsafe extern "C" fn(*mut prvm_edict_t),
    pub unlink_edict: unsafe extern "C" fn(*mut prvm_edict_t),
    pub remove_skeleton: unsafe extern "C" fn(*mut Prog, *mut prvm_edict_t),
    pub expand_renderentities: unsafe extern "C" fn(c_int),
    /// R_DecalSystem_Reset
    pub reset_decals: unsafe extern "C" fn(*mut c_void),
    /// CL_GetModelFromEdict, CL_GetTagMatrix
    pub model_of: unsafe extern "C" fn(*mut prvm_edict_t) -> *mut model_t,
    pub tag_matrix: unsafe extern "C" fn(*mut Prog, *mut matrix4x4_t, *mut prvm_edict_t, c_int, *mut f32) -> c_int,
    pub angles_from_vectors: unsafe extern "C" fn(*mut f32, *const f32, *const f32, bool),
    pub invert_full: unsafe extern "C" fn(*mut matrix4x4_t, *const matrix4x4_t) -> c_int,
}

extern "C" {
    static xrs_csqc_env: Env;
}

#[inline(always)]
fn env() -> &'static Env {
    // SAFETY: the engine's constant table
    unsafe { &*core::ptr::addr_of!(xrs_csqc_env) }
}

/// the client's program, if it is loaded
#[inline(always)]
unsafe fn loaded() -> Option<Vm> {
    let prog = env().prog;
    (*prog).loaded.then_some(Vm(prog))
}

/// sets a parameter
#[inline(always)]
unsafe fn pass(vm: Vm, ofs: usize, v: f32) {
    *(*vm.0).globals.fp.add(ofs) = v;
}
#[inline(always)]
unsafe fn pass3(vm: Vm, ofs: usize, v: Vec3) {
    set3((*vm.0).globals.fp.add(ofs), v);
}

/// the time and the player's entity as `self`, as every function of the program finds them
#[inline(always)]
unsafe fn set_time_and_self(vm: Vm) {
    let cl = env().cl;
    *global!(vm, time) = (*cl).time as f32;
    let entities = (&raw const (*cl).csqc_server2csqcentitynumber).cast::<u16>();
    *global!(vm, self_).cast::<c_int>() = *entities.offset((*cl).playerentity as isize) as c_int;
}

/// calls a function with a text, which is gone from the temporary strings afterwards
unsafe fn call_with_text(vm: Vm, text: *const c_char, len: usize, function: c_int, error: &'static CStr) {
    set_time_and_self(vm);
    let cursize = (*vm.0).tempstringsbuf.cursize;
    *(*vm.0).globals.ip.add(PARM0) = (env().set_tempstring)(vm.0, text, len);
    vm.execute(function, error);
    (*vm.0).tempstringsbuf.cursize = cursize;
}

/// CL_VM_PreventInformationLeaks
///
/// # Safety
/// As all of these: the engine has started, and its client's program is loaded or never was.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_preventleaks() {
    if let Some(vm) = loaded() {
        (env().clear_trace_globals)(vm.0);
        *global!(vm, trace_networkentity) = 0.0;
    }
}

/// CL_VM_UpdateDmgGlobals
///
/// # Safety
/// As xrs_csqc_preventleaks; `origin` points to three floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_updatedamage(take: c_int, save: c_int, origin: *const f32) {
    if let Some(vm) = loaded() {
        *global!(vm, dmg_take) = take as f32;
        *global!(vm, dmg_save) = save as f32;
        set3(global!(vm, dmg_origin), get3(origin));
    }
}

/// CSQC_UpdateNetworkTimes
///
/// # Safety
/// As xrs_csqc_preventleaks.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_updatenetworktimes(new: f64, old: f64) {
    if let Some(vm) = loaded() {
        *global!(vm, servertime) = new as f32;
        *global!(vm, serverprevtime) = old as f32;
        *global!(vm, serverdeltatime) = (new - old) as f32;
    }
}

/// CL_VM_UpdateIntermissionState
///
/// # Safety
/// As xrs_csqc_preventleaks.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_updateintermission(state: c_int) {
    if let Some(vm) = loaded() {
        *global!(vm, intermission) = state as f32;
    }
}

/// CL_VM_UpdateShowingScoresState
///
/// # Safety
/// As xrs_csqc_preventleaks.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_updateshowingscores(state: c_int) {
    if let Some(vm) = loaded() {
        *global!(vm, sb_showscores) = state as f32;
    }
}

/// CL_VM_InputEvent: a key went down (0) or up (1), or the mouse moved by (2) or to (3); true if the program used it
///
/// # Safety
/// As xrs_csqc_preventleaks.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_inputevent(kind: c_int, x: f32, y: f32) -> bool {
    let Some(vm) = loaded() else { return false };
    let function = (*vm.0).funcoffsets.CSQC_InputEvent;
    if function == 0 {
        return false;
    }
    set_time_and_self(vm);
    pass(vm, PARM0, kind as f32);
    pass(vm, PARM1, x);
    pass(vm, PARM2, y);
    vm.execute(function, c"QC function CSQC_InputEvent is missing");
    vm.float(OFS_RETURN) != 0.0
}

/// What CL_VM_UpdateView does in the program, for the C that keeps the view: the globals and CSQC_UpdateView.
///
/// # Safety
/// The client's program is loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_updateview(frametime: f64) {
    let (vm, env) = (Vm(env().prog), env());
    set_time_and_self(vm);
    (env.set_globals)(frametime);
    // polygonbegin without the parameter for 2D has to guess
    (*vm.0).polygonbegin_guess2d = false;
    (env.collect_garbage)(vm.0);
    // width, height, and whether the game has the keyboard (EXT_CSQC_1)
    if on(env.lowres) {
        pass(vm, PARM0, (*env.vid_conwidth).value);
        pass(vm, PARM1, (*env.vid_conheight).value);
    } else {
        pass(vm, PARM0, *env.vid_width as f32);
        pass(vm, PARM1, *env.vid_height as f32);
    }
    pass(vm, PARM2, (*env.key_dest == KEY_GAME) as u8 as f32);
    vm.execute((*vm.0).funcoffsets.CSQC_UpdateView, c"QC function CSQC_UpdateView is missing");
}

/// What CL_VM_DrawHud does, for programs that draw only the HUD (CSQC_SIMPLE)
///
/// # Safety
/// The client's program is loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_drawhud(frametime: f64) {
    let (vm, env) = (Vm(env().prog), env());
    set_time_and_self(vm);
    (env.set_globals)(frametime);
    (env.collect_garbage)(vm.0);
    let parameters = || {
        pass3(vm, PARM0, [(*env.vid_conwidth).integer as f32, (*env.vid_conheight).integer as f32, 0.0]);
        pass(vm, PARM1, *env.showscores as u8 as f32);
    };
    parameters();
    vm.execute((*vm.0).funcoffsets.CSQC_DrawHud, c"QC function CSQC_DrawHud is missing");
    let cl = env.cl;
    if (*vm.0).funcoffsets.CSQC_DrawScores != 0 {
        parameters();
        if *env.key_dest != KEY_MENU {
            vm.execute((*vm.0).funcoffsets.CSQC_DrawScores, c"QC function CSQC_DrawScores is missing");
        }
    } else if (*env.showscores || ((*cl).stats[STAT_HEALTH] <= 0 && on(env.deathscoreboard))) && (*cl).islocalgame == 0 {
        (env.scoreboard)();
    }
}

/// CL_VM_Parse_TempEntity: true if the program read the effect, otherwise the message is where it was
///
/// # Safety
/// As xrs_csqc_preventleaks.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_parse_tempentity() -> bool {
    let Some(vm) = loaded() else { return false };
    let function = (*vm.0).funcoffsets.CSQC_Parse_TempEntity;
    if function == 0 {
        return false;
    }
    let message = env().message;
    let start = (*message).readcount;
    set_time_and_self(vm);
    vm.execute(function, c"QC function CSQC_Parse_TempEntity is missing");
    let handled = vm.float(OFS_RETURN) != 0.0;
    if !handled {
        (*message).readcount = start;
        (*message).badread = false;
    }
    handled
}

/// CL_VM_Parse_StuffCmd: commands from the server
///
/// # Safety
/// As xrs_csqc_preventleaks; `msg` is a string of `len` characters.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_parse_stuffcmd(msg: *const c_char, len: usize) {
    let env = env();
    if CStr::from_ptr(msg).to_bytes().starts_with(b"csqc") {
        // the server sets csqc_progcrc and csqc_progsize, which are read only to anyone else
        let flags = (*env.progcrc).flags;
        (*env.progcrc).flags &= !CF_READONLY;
        (*env.progsize).flags &= !CF_READONLY;
        (env.execute_string)(msg, len);
        (*env.progsize).flags = flags;
        (*env.progcrc).flags = flags;
        return;
    }
    match loaded() {
        Some(vm) if (*vm.0).funcoffsets.CSQC_Parse_StuffCmd != 0 => {
            call_with_text(vm, msg, len, (*vm.0).funcoffsets.CSQC_Parse_StuffCmd, c"QC function CSQC_Parse_StuffCmd is missing")
        }
        _ => (env.add_command)(msg),
    }
}

/// CL_VM_Parse_CenterPrint
///
/// # Safety
/// As xrs_csqc_preventleaks; `msg` is a string of `len` characters.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_parse_centerprint(msg: *const c_char, len: usize) {
    match loaded() {
        Some(vm) if (*vm.0).funcoffsets.CSQC_Parse_CenterPrint != 0 => {
            call_with_text(vm, msg, len, (*vm.0).funcoffsets.CSQC_Parse_CenterPrint, c"QC function CSQC_Parse_CenterPrint is missing")
        }
        _ => (env().center_print)(msg),
    }
}

/// CSQC_AddPrintText: text for CSQC_Parse_Print, which gets whole lines
///
/// # Safety
/// As xrs_csqc_preventleaks; `msg` is a string of `len` characters.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_addprinttext(msg: *const c_char, len: usize) {
    let vm = match loaded() {
        Some(vm) if (*vm.0).funcoffsets.CSQC_Parse_Print != 0 => vm,
        _ => return (env().print)(msg),
    };
    let cl = env().cl;
    let buf = (&raw mut (*cl).csqc_printtextbuf).cast::<c_char>();
    let used = (*cl).csqc_printtextbuf_len;
    let ends_line = len > 0 && matches!(*msg.add(len - 1) as u8, b'\n' | b'\r');
    if ends_line || used + len + 1 < MAX_INPUTLINE {
        // with the 0 at its end if that fits
        core::ptr::copy_nonoverlapping(msg, buf.add(used), (len + 1).min(MAX_INPUTLINE - used));
        // (the C counts what didn't fit too, and reads that much)
        (*cl).csqc_printtextbuf_len = (used + len).min(MAX_INPUTLINE);
        if !ends_line {
            return;
        }
    }
    // (a text that doesn't fit and doesn't end a line is lost, as in the C)
    call_with_text(vm, buf, (*cl).csqc_printtextbuf_len, (*vm.0).funcoffsets.CSQC_Parse_Print, c"QC function CSQC_Parse_Print is missing");
    *buf = 0;
    (*cl).csqc_printtextbuf_len = 0;
}

/// CL_VM_Event_Sound: a sound starts; true if the program plays it
///
/// # Safety
/// As xrs_csqc_preventleaks; `sound` is the number of a sound, `pos` points to three floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_event_sound(sound: c_int, volume: f32, channel: c_int, attenuation: f32, ent: c_int, pos: *const f32, flags: c_int, speed: f32) -> bool {
    let Some(vm) = loaded() else { return false };
    let function = (*vm.0).funcoffsets.CSQC_Event_Sound;
    if function == 0 {
        return false;
    }
    set_time_and_self(vm);
    pass(vm, PARM0, ent as f32);
    pass(vm, PARM1, channel as f32);
    let name = (&raw const (*env().cl).sound_name).cast::<[c_char; 128]>().offset(sound as isize).cast::<c_char>();
    *(*vm.0).globals.ip.add(PARM2) = (env().set_tempstring)(vm.0, name, CStr::from_ptr(name).count_bytes());
    pass(vm, PARM3, volume);
    pass(vm, PARM4, attenuation);
    pass3(vm, PARM5, get3(pos));
    pass(vm, PARM6, speed * 100.0);
    pass(vm, PARM7, flags as f32);
    vm.execute(function, c"QC function CSQC_Event_Sound is missing");
    vm.float(OFS_RETURN) != 0.0
}

/// CLVM_end_increase_edicts: links the entities again after they have moved
///
/// # Safety
/// `prog` is the client's program, loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_end_increase_edicts(prog: *mut Prog) {
    // (the C counts from 1 but starts at the first, so world is linked and the last entity isn't)
    for i in 0..(*prog).num_edicts - 1 {
        let ed = (*prog).edicts.offset(i as isize);
        if !(*ed).free {
            (env().link_edict)(ed);
        }
    }
}

/// the render entity of an edict
unsafe fn render_entity(num: c_int) -> *mut entity_render_t {
    (*env().cl).csqcrenderentities.offset(num as isize)
}

/// CLVM_init_edict
///
/// # Safety
/// `ed` is an edict of `prog`, the client's program.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_init_edict(prog: *mut Prog, ed: *mut prvm_edict_t) {
    let num = Vm(prog).num_for(ed);
    (env().expand_renderentities)(num);
    // don't move on the first frame
    (*(*ed).priv_.server).move_ = false;
    let render = render_entity(num);
    core::ptr::write_bytes(render, 0, 1);
    (*render).shadertime = (*env().cl).time;
}

/// CLVM_free_edict
///
/// # Safety
/// `ed` is an edict of `prog`, the client's program, that xrs_csqc_init_edict has seen.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_free_edict(prog: *mut Prog, ed: *mut prvm_edict_t) {
    let render = render_entity(Vm(prog).num_for(ed));
    (env().reset_decals)((&raw mut (*render).decalsystem).cast());
    core::ptr::write_bytes(render, 0, 1);
    (env().unlink_edict)(ed);
    core::ptr::write_bytes((*ed).fields.fp, 0, (*prog).entityfields as usize);
    (env().remove_skeleton)(prog, ed);
}

/// CLVM_count_edicts
///
/// # Safety
/// `prog` is the client's program, loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_count_edicts(prog: *mut Prog) {
    let vm = Vm(prog);
    let (mut active, mut models, mut solid) = (0, 0, 0);
    for i in 0..(*prog).num_edicts {
        let ed = (*prog).edicts.offset(i as isize);
        if (*ed).free {
            continue;
        }
        active += 1;
        solid += (*field!(vm, ed, solid) != 0.0) as c_int;
        models += (*field!(vm, ed, model).cast::<c_int>() != 0) as c_int;
    }
    (env().printf)(c"num_edicts:%3i\n".as_ptr(), (*prog).num_edicts);
    (env().printf)(c"active    :%3i\n".as_ptr(), active);
    (env().printf)(c"view      :%3i\n".as_ptr(), models);
    (env().printf)(c"touch     :%3i\n".as_ptr(), solid);
}

/// MakeDownloadPacket: the message `count` of those that put the program in a demo as a download; false after the last
///
/// # Safety
/// `filename` is a string, `data` points to `len` bytes, `buf` is a message with room for more than 7 bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_downloadpacket(filename: *const c_char, data: *const u8, len: usize, crc: c_int, count: c_int, buf: *mut sizebuf_t, protocol: c_int) -> bool {
    if protocol == PROTOCOL_QUAKEWORLD {
        return false; // which has no CSQC
    }
    let mut text = [0 as c_char; 1024];
    // a byte, a long and a short before the data
    let size = (*buf).maxsize - 7;
    let packets = (len as c_int).wrapping_add(size - 1) / size;
    (*buf).cursize = 0;
    match count {
        0 => {
            (env().snprintf)(text.as_mut_ptr(), text.len(), c"\ncl_downloadbegin %lu %s\n".as_ptr(), len as c_ulong, filename);
        }
        n if n >= 1 && n <= packets => {
            let start = (n - 1).wrapping_mul(size);
            let bytes = (len as c_int).wrapping_sub(start).min(size);
            let sb = &mut *buf;
            buffer::put(sb, [SVC_DOWNLOADDATA]);
            buffer::put(sb, start.to_le_bytes());
            write::short(sb, bytes);
            core::ptr::copy_nonoverlapping(data.offset(start as isize), buffer::get_space(sb, bytes), bytes as usize);
            return true;
        }
        n if n == packets.wrapping_add(1) => {
            (env().snprintf)(text.as_mut_ptr(), text.len(), c"\ncl_downloadfinished %lu %d\n".as_ptr(), len as c_ulong, crc);
        }
        _ => return false,
    }
    buffer::put(&mut *buf, [SVC_STUFFTEXT]);
    write::xrs_msg_write_string(buf, text.as_ptr());
    true
}

/// The end of CL_VM_Init: the globals and world of a program that has just been loaded, and CSQC_Init
///
/// # Safety
/// The client's program is loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_start() {
    let (vm, env) = (Vm(env().prog), env());
    let (prog, cl) = (vm.0, env.cl);
    let has = |ofs: c_int| ofs >= 0;
    // OP_STATE needs these
    if has((*prog).fieldoffsets.nextthink) && has((*prog).fieldoffsets.frame) && has((*prog).fieldoffsets.think) && has((*prog).globaloffsets.self_) {
        (*prog).flag |= PRVM_OP_STATE;
    }
    *global!(vm, time) = (*cl).time as f32;
    *global!(vm, self_).cast::<c_int>() = 0;
    *global!(vm, mapname).cast::<c_int>() = (env.set_enginestring)(prog, (&raw const (*cl).worldbasename).cast());
    *global!(vm, player_localnum) = ((*cl).realplayerentity - 1) as f32;
    *global!(vm, player_localentnum) = (*cl).viewentity as f32;

    let world = (*prog).edicts;
    *field!(vm, world, message).cast::<c_int>() = (env.set_enginestring)(prog, (&raw const (*cl).worldmessage).cast());
    let (mins, maxs) = ((*cl).world.mins, (*cl).world.maxs);
    set3(field!(vm, world, mins), mins);
    set3(field!(vm, world, maxs), maxs);
    set3(field!(vm, world, absmin), mins);
    set3(field!(vm, world, absmax), maxs);
    *field!(vm, world, solid) = SOLID_BSP;
    *field!(vm, world, modelindex) = 1.0;
    *field!(vm, world, model).cast::<c_int>() = (env.set_enginestring)(prog, (&raw const (*(*cl).worldmodel).name).cast());

    if (*prog).funcoffsets.CSQC_Init != 0 {
        // CSQC_SIMPLE engines pass 0, the others 1
        pass(vm, PARM0, 1.0);
        // always with "DarkPlaces", so that programs know it whatever the game's name
        let mut name = [0 as c_char; 1024];
        (env.snprintf)(name.as_mut_ptr(), name.len(), c"DarkPlaces %s".as_ptr(), *env.gamename);
        *(*prog).globals.ip.add(PARM1) = (env.set_enginestring)(prog, name.as_ptr());
        pass(vm, PARM2, 1.0);
        vm.execute((*prog).funcoffsets.CSQC_Init, c"QC function CSQC_Init is missing");
    }
    // from here on it counts as initialized
    (*prog).inittime = *env.realtime;
    (*cl).csqc_vidvars.drawcrosshair = false;
    (*cl).csqc_vidvars.drawenginesbar = false;

    // CL_VM_UpdateCoopDeathmatchGlobals: known since the server's info; an unknown kind of game is neither
    if (*prog).loaded {
        *global!(vm, coop) = ((*cl).gametype == GAME_COOP) as u8 as f32;
        *global!(vm, deathmatch) = ((*cl).gametype == GAME_DEATHMATCH) as u8 as f32;
    }
}

/// The start of CL_VM_ShutDown: CSQC_Shutdown
///
/// # Safety
/// As xrs_csqc_preventleaks.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_stop() {
    if let Some(vm) = loaded() {
        *global!(vm, time) = (*env().cl).time as f32;
        *global!(vm, self_).cast::<c_int>() = 0;
        if (*vm.0).funcoffsets.CSQC_Shutdown != 0 {
            vm.execute((*vm.0).funcoffsets.CSQC_Shutdown, c"QC function CSQC_Shutdown is missing");
        }
    }
}

/// PRVM_EDICT_NUM
unsafe fn edict_num(vm: Vm, num: c_int) -> *mut prvm_edict_t {
    let mut num = num as u32;
    if num >= (*vm.0).max_edicts as u32 {
        num = (env().edict_error)(vm.0, num, c"csqc.rs".as_ptr(), line!() as c_int);
    }
    (*vm.0).edicts.add(num as usize)
}

/// CL_VM_GetEntitySoundOrigin: where the sounds of an entity of the program come from
///
/// # Safety
/// The client's program is loaded; `out` points to three floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_soundorigin(entnum: c_int, out: *mut f32) -> bool {
    let vm = Vm(env().prog);
    let ed = edict_num(vm, entnum.wrapping_sub(MAX_EDICTS as c_int));
    if (*ed).free {
        return false;
    }
    let model = (env().model_of)(ed);
    let mut origin = get3(field!(vm, ed, origin));
    let mut matrix = Matrix4x4::IDENTITY;
    if (env().tag_matrix)(vm.0, (&raw mut matrix).cast(), ed, 0, null_mut()) == 0 {
        origin = matrix.origin();
    }
    if !model.is_null() && (*model).soundfromcenter != 0 {
        let (mins, maxs) = ((*model).normalmins, (*model).normalmaxs);
        origin = core::array::from_fn(|i| origin[i] + 0.5 * mins[i] + 0.5 * maxs[i]);
    }
    set3(out, origin);
    true
}

/// CL_VM_TransformView: has the entity a camera_transform? With all of the pointers, that changes the view (of a
/// portal or camera), its clipping plane, and says where to see from.
///
/// # Safety
/// The client's program is loaded; the pointers are null or valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_transformview(entnum: c_int, view: *mut matrix4x4_t, clipplane: *mut mplane_t, visorigin: *mut f32) -> bool {
    let vm = Vm(env().prog);
    let ed = edict_num(vm, entnum);
    let function = *field!(vm, ed, camera_transform).cast::<c_int>();
    if function == 0 {
        return false;
    }
    if view.is_null() || clipplane.is_null() || visorigin.is_null() {
        return true;
    }
    let before = *view.cast::<Matrix4x4>();
    let [forward, left, up, origin] = columns(&before);
    let mut angles = [0.0; 3];
    (env().angles_from_vectors)(angles.as_mut_ptr(), forward.as_ptr(), up.as_ptr(), false);
    *global!(vm, time) = (*env().cl).time as f32;
    *global!(vm, self_).cast::<c_int>() = entnum;
    pass3(vm, PARM0, origin);
    pass3(vm, PARM1, angles);
    set3(global!(vm, v_forward), forward);
    set3(global!(vm, v_right), left.map(|x| -x));
    set3(global!(vm, v_up), up);
    set3(global!(vm, trace_endpos), origin);
    vm.execute(function, c"QC function e.camera_transform is missing");
    let origin = vm.vector(OFS_RETURN);
    let directions = vm.directions();
    set3(visorigin, get3(global!(vm, trace_endpos)));
    let mut inverse = Matrix4x4::IDENTITY;
    (env().invert_full)((&raw mut inverse).cast(), view);
    let after = from_columns(directions, origin);
    *view.cast::<Matrix4x4>() = after;
    // the plane goes with the view
    let plane = (&raw mut (*clipplane).__bindgen_anon_1.normal_and_dist).cast::<[f32; 4]>();
    let [x, y, z, d] = *plane;
    *plane = after.concat(&inverse).transform_positive_plane(x, y, z, d);
    true
}
