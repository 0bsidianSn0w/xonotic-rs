// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), bones_was_here, David Knapp (Cloudwalk) and dresk
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/sv_phys.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! A frame of the server: every entity thinks and moves. And a client's move that is run when it arrives.

use super::edict::{execute, global, prog, Ed};
use super::engine::*;
use super::link::{link, link_and_touch, touch_triggers};
use super::math::{int, max};
use super::pusher::physics_pusher;
use super::simple::{noclip, physics_follow, physics_step, step_water};
use super::think::{run_think, thinks_this_frame};
use super::toss::physics_toss;
use super::velocity::check_velocity;
use super::walk::walk_move;
use super::water::check_water;
use super::*;
use core::ffi::CStr;

/// QuakeC has movetypes of its own, which the engine leaves alone
unsafe fn unknown_movetype(message: &CStr, movetype: i32) {
    if !(MOVETYPE_USER_FIRST..=MOVETYPE_USER_LAST).contains(&movetype) {
        Con_Printf(message.as_ptr(), movetype);
    }
}

/// SV_Physics_Entity: everything but the clients
unsafe fn physics_entity(ent: Ed) {
    // A new projectile doesn't move in its first frame, which would disturb interpolation and trails. (It would only
    // if its number is higher than its owner's.)
    let runmove = (*ent.private()).move_;
    (*ent.private()).move_ = true;
    if !runmove && sv_gameplayfix_delayprojectiles.integer > 0 {
        return;
    }
    match int(*ent.movetype()) {
        MOVETYPE_PUSH | MOVETYPE_FAKEPUSH => physics_pusher(ent),
        MOVETYPE_NONE => {
            // most entities, and most of them don't think
            if thinks_this_frame(ent) {
                run_think(ent);
            }
        }
        MOVETYPE_FOLLOW => {
            if run_think(ent) {
                physics_follow(ent);
            }
        }
        MOVETYPE_NOCLIP => {
            if run_think(ent) {
                check_water(ent);
                noclip(ent);
            }
            link(ent);
        }
        MOVETYPE_STEP => {
            physics_step(ent);
            if run_think(ent) {
                step_water(ent);
            }
        }
        MOVETYPE_WALK => {
            if run_think(ent) {
                walk_move(ent);
            }
        }
        MOVETYPE_TOSS | MOVETYPE_BOUNCE | MOVETYPE_BOUNCEMISSILE | MOVETYPE_FLYMISSILE | MOVETYPE_FLY | MOVETYPE_FLY_WORLDONLY => {
            if run_think(ent) {
                physics_toss(ent);
            }
        }
        MOVETYPE_PHYSICS => {
            if run_think(ent) {
                link_and_touch(ent);
            }
        }
        other => unknown_movetype(c"SV_Physics: bad movetype %i\n", other),
    }
}

/// SV_Physics_ClientEntity_NoThink: a client's move alone, so that it matches the client's prediction. It thinks in
/// the server's frames.
unsafe fn client_move_only(ent: Ed) {
    const BAD: &CStr = c"SV_Physics_ClientEntity_NoThink: bad movetype %i\n";
    match int(*ent.movetype()) {
        // depends on think times, so it can't be predicted
        other @ (MOVETYPE_PUSH | MOVETYPE_FAKEPUSH) => Con_Printf(BAD.as_ptr(), other),
        MOVETYPE_NONE | MOVETYPE_PHYSICS => {}
        MOVETYPE_FOLLOW => physics_follow(ent),
        MOVETYPE_NOCLIP => noclip(ent),
        MOVETYPE_STEP => physics_step(ent),
        MOVETYPE_TOSS | MOVETYPE_BOUNCE | MOVETYPE_BOUNCEMISSILE | MOVETYPE_FLYMISSILE => physics_toss(ent),
        MOVETYPE_WALK | MOVETYPE_FLY | MOVETYPE_FLY_WORLDONLY => walk_move(ent),
        other => unknown_movetype(BAD, other),
    }
}

/// SV_Physics_ClientMove: host_client's move, run when it arrives
unsafe fn client_move() {
    let ent = host_client().edict();
    // the player physics need the real frametime, thinking has 0
    *global::frametime() = frametime() as f32;
    SV_PlayerPhysics();

    *global::time() = time() as f32;
    *global::frametime() = 0.0;
    pre_think(ent);
    *global::frametime() = frametime() as f32;

    check_velocity(ent);
    client_move_only(ent);

    *global::time() = time() as f32;
    *global::frametime() = 0.0;
    post_think(ent);
    *global::frametime() = frametime() as f32;
    store_fixangle(ent);
}

unsafe fn pre_think(ent: Ed) {
    *global::self_() = ent.num();
    execute((*prog()).funcoffsets.PlayerPreThink, c"QC function PlayerPreThink is missing");
}

unsafe fn post_think(ent: Ed) {
    *global::self_() = ent.num();
    execute((*prog()).funcoffsets.PlayerPostThink, c"QC function PlayerPostThink is missing");
}

/// the physics want the client to look there: kept for the next message to it
unsafe fn store_fixangle(ent: Ed) {
    if *ent.fixangle() != 0.0 {
        host_client().set_fixangle(*ent.angles());
        *ent.fixangle() = 0.0;
    }
}

/// whether host_client's moves are not run when they arrive
#[inline(always)]
unsafe fn moves_here() -> bool {
    *host_client().inputtimeout() <= 0.0
}

/// SV_Physics_ClientEntity_PreThink
unsafe fn client_pre_think(ent: Ed) {
    // FrikBot relies on no physics for clients that aren't connected
    if !host_client().begun() {
        return;
    }
    check_velocity(ent);
    if moves_here() {
        SV_PlayerPhysics();
    }
    check_velocity(ent);
    *global::time() = time() as f32;
    pre_think(ent);
    check_velocity(ent);
}

/// SV_Physics_ClientEntity_PostThink
unsafe fn client_post_think(ent: Ed) {
    if !host_client().begun() {
        return;
    }
    check_velocity(ent);
    *global::time() = time() as f32;
    post_think(ent);
    check_velocity(ent);
    store_fixangle(ent);

    // until its moves are run in the server's frames again
    let timeout = host_client().inputtimeout();
    *timeout = if *timeout as f64 > frametime() { (*timeout as f64 - frametime()) as f32 } else { 0.0 };
}

/// SV_Physics_ClientEntity
unsafe fn client_entity(ent: Ed) {
    if !host_client().begun() {
        host_client().clear_cmd();
        return;
    }
    check_velocity(ent);

    // unlike other entities, clients also move if they were removed while thinking
    match int(*ent.movetype()) {
        MOVETYPE_PUSH | MOVETYPE_FAKEPUSH => physics_pusher(ent),
        MOVETYPE_NONE => {
            if thinks_this_frame(ent) {
                run_think(ent);
            }
        }
        MOVETYPE_FOLLOW => {
            run_think(ent);
            if moves_here() {
                physics_follow(ent);
            }
        }
        MOVETYPE_NOCLIP => {
            run_think(ent);
            if moves_here() {
                check_water(ent);
                noclip(ent);
            }
        }
        MOVETYPE_STEP => {
            if moves_here() {
                physics_step(ent);
            }
            if run_think(ent) {
                step_water(ent);
            }
        }
        MOVETYPE_WALK | MOVETYPE_FLY | MOVETYPE_FLY_WORLDONLY => {
            run_think(ent);
            if moves_here() {
                walk_move(ent);
            }
        }
        MOVETYPE_TOSS | MOVETYPE_BOUNCE | MOVETYPE_BOUNCEMISSILE | MOVETYPE_FLYMISSILE => {
            run_think(ent);
            if moves_here() {
                physics_toss(ent);
            }
        }
        MOVETYPE_PHYSICS => {
            run_think(ent);
        }
        other => unknown_movetype(c"SV_Physics_ClientEntity: bad movetype %i\n", other),
    }

    check_velocity(ent);
    link_and_touch(ent);
    check_velocity(ent);
}

/// Runs `f` for every client's entity, with host_client set. Callbacks can change host_client and svs.maxclients.
#[inline(always)]
unsafe fn for_clients(f: impl Fn(Ed)) -> (i32, Ed) {
    let mut i = 1;
    let mut ent = Ed::of(1, 3051);
    set_host_client(Client::first());
    while i <= maxclients() {
        if !ent.free() {
            f(ent);
        }
        i += 1;
        ent = ent.next();
        set_host_client(host_client().next());
    }
    (i, ent)
}

/// SV_Physics
unsafe fn physics() {
    let prog = prog();
    PRVM_GarbageCollection(prog);

    let world_is_self = || {
        *global::self_() = 0;
        *global::other() = 0;
        *global::time() = time() as f32;
    };
    world_is_self();
    *global::frametime() = frametime() as f32;
    execute((*prog).funcoffsets.StartFrame, c"QC function StartFrame is missing");
    xrs_svphys_odeframe();

    if *global::force_retouch() > 0.0 {
        // also what doesn't move
        let (mut i, mut ent) = (1, Ed::of(1, 3039));
        while i < (*prog).num_edicts {
            if !ent.free() {
                touch_triggers(ent);
            }
            i += 1;
            ent = ent.next();
        }
    }

    let (mut i, mut ent) = if sv_gameplayfix_consistentplayerprethink.integer != 0 {
        for_clients(|ent| client_pre_think(ent));
        for_clients(|ent| client_entity(ent));
        for_clients(|ent| client_post_think(ent))
    } else {
        for_clients(|ent| {
            client_pre_think(ent);
            client_entity(ent);
            client_post_think(ent);
        })
    };

    if sv_freezenonclients.integer == 0 {
        // (num_edicts grows if something spawns)
        while i < (*prog).num_edicts {
            if !ent.free() {
                physics_entity(ent);
            }
            i += 1;
            ent = ent.next();
        }
        // again for what was spawned in this frame with a lower number
        if sv_gameplayfix_delayprojectiles.integer < 0 {
            i = maxclients().wrapping_add(1);
            ent = Ed::of(i, 3089);
            while i < (*prog).num_edicts {
                if !(*ent.private()).move_ && !ent.free() {
                    physics_entity(ent);
                }
                i += 1;
                ent = ent.next();
            }
        }
    }

    let retouch = global::force_retouch();
    if *retouch > 0.0 {
        *retouch = max(0.0, *retouch - 1.0);
    }
    if (*prog).funcoffsets.EndFrame != 0 {
        world_is_self();
        execute((*prog).funcoffsets.EndFrame, c"QC function EndFrame is missing");
    }

    // the last ones were removed
    while PRVM_ED_CanAlloc(prog, Ed::of((*prog).num_edicts.wrapping_sub(1), 3108)) {
        (*prog).num_edicts -= 1;
    }
    if sv_freezenonclients.integer == 0 {
        *xrs_svphys_env.time += frametime();
    }
}

/// # Safety
/// As the C: a server that runs
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_physics() {
    physics()
}

/// # Safety
/// As the C: a server that runs, host_client is set
#[no_mangle]
pub unsafe extern "C" fn xrs_sv_physics_clientmove() {
    client_move()
}
