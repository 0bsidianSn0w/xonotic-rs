// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/csprogs.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the engine does around its calls into the client's program: CSQC entities in a message from the server, and the
//! globals set before the view is drawn.

use super::vm::*;
use crate::matrix::Matrix4x4;
use core::ffi::c_int;

/// CSQC_ReadEntities: entities to spawn, update and remove, each a call that reads the rest from the message
///
/// # Safety
/// The client's program is one that has been loaded or never was.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_readentities() {
    let (vm, cl, message) = (Vm(env().prog), env().cl, env().message);
    let prog = vm.0;
    if !(*prog).loaded {
        (env().host_error)(c"CSQC_ReadEntities: CSQC is not loaded".as_ptr());
    }
    let this = || global!(vm, self_).cast::<c_int>();
    let parameter = |v: f32| *(*prog).globals.fp.add(PARM0) = v;
    *global!(vm, time) = (*cl).time as f32;
    // (16 bits, which edict numbers have)
    let before = *this() as u16;
    loop {
        let word = (env().read_short)(message) as u16;
        if word == 0 || (*message).badread {
            break;
        }
        let num = word & 0x7FFF;
        // the edict that the program has for the server's entity, 0 for none
        let edict = (&raw mut (*cl).csqc_server2csqcentitynumber).cast::<u16>().add(num as usize);
        *this() = *edict as c_int;
        if word & 0x8000 != 0 {
            // (one that is gone already is no error: the message can come twice)
            if *edict != 0 {
                vm.execute((*prog).funcoffsets.CSQC_Ent_Remove, c"QC function CSQC_Ent_Remove is missing");
                *edict = 0;
            }
            continue;
        }
        let new = *edict == 0;
        if new {
            if (*prog).funcoffsets.CSQC_Ent_Spawn == 0 {
                let ed = (env().edict_alloc)(prog);
                *field!(vm, ed, entnum) = num as f32;
                *edict = vm.num_for(ed) as u16;
            } else {
                // entity(float entnum) CSQC_Ent_Spawn; it should set entnum, and can return world
                parameter(num as f32);
                *this() = 0;
                vm.execute((*prog).funcoffsets.CSQC_Ent_Spawn, c"QC function CSQC_Ent_Spawn is missing");
                *edict = vm.num_for(edict!(vm, vm.int(OFS_RETURN))) as u16;
            }
            *this() = *edict as c_int;
        }
        parameter(new as u8 as f32);
        vm.execute((*prog).funcoffsets.CSQC_Ent_Update, c"QC function CSQC_Ent_Update is missing");
    }
    *this() = before as c_int;
}

/// CSQC_SetGlobals: the time, input, view and player, before CSQC_UpdateView and CSQC_DrawHud
///
/// # Safety
/// The client's program is loaded.
#[no_mangle]
pub unsafe extern "C" fn xrs_csqc_setglobals(frametime: f64) {
    let (vm, cl) = (Vm(env().prog), env().cl);
    {
        let cl = &mut *cl;
        let cmd = &cl.movecmd[0];
        *global!(vm, time) = cl.time as f32;
        // (no wall clock in programs whose state is hashed for comparison)
        *global!(vm, cltime) = if on(env().statehash) { cl.time } else { *env().realtime } as f32;
        *global!(vm, frametime) = frametime as f32;
        *global!(vm, servercommandframe) = *env().servermovesequence as f32;
        *global!(vm, clientcommandframe) = cmd.sequence as f32;
        set3(global!(vm, input_angles), cl.viewangles);
        *global!(vm, input_buttons) = cmd.buttons as f32;
        set3(global!(vm, input_movevalues), [cmd.forwardmove, cmd.sidemove, cmd.upmove]);
        cl.csqc_vieworigin = cl.csqc_vieworiginfromengine;
        cl.csqc_viewangles = cl.csqc_viewanglesfromengine;

        let view = &raw const (*cl.entities.offset(cl.viewentity as isize)).render.matrix;
        set3(global!(vm, pmove_org), (*view.cast::<Matrix4x4>()).origin());
        set3(global!(vm, pmove_vel), cl.movement_velocity);
        *global!(vm, pmove_onground) = cl.onground as u8 as f32;
        *global!(vm, pmove_inwater) = cl.inwater as u8 as f32;

        set3(global!(vm, view_angles), cl.viewangles);
        set3(global!(vm, view_punchangle), cl.punchangle);
        set3(global!(vm, view_punchvector), cl.punchvector);
        *global!(vm, maxclients) = cl.maxclients as f32;
        *global!(vm, player_localentnum) = cl.viewentity as f32;
    }
    (env().recalc_view)();
}
