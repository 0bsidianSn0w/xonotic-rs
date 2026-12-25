// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Sounds, and the effects of the engine that a program can call: particles, flashes, beams, with their sounds.

use super::vm::*;
use crate::particles::random::rand;
use crate::sys::{model_t, sfx_t};
use core::ffi::{c_int, CStr};
use core::ptr::null_mut;

/// a volume of 0-1 and an attenuation of 0-4; else false, with a warning (not for what isn't a number)
#[inline(always)]
unsafe fn audible(vm: Vm, func: &CStr, volume: f32, attenuation: f32) -> bool {
    if volume < 0.0 || volume > 1.0 {
        warning!(vm, c"%s: volume must be in range 0-1\n", func.as_ptr());
    } else if attenuation < 0.0 || attenuation > 4.0 {
        warning!(vm, c"%s: attenuation must be in range 0-4\n", func.as_ptr());
    } else {
        return true;
    }
    false
}

/// #8 void(entity e, float chan, string samp, float volume, float atten[, float pitchchange[, float flags]]) sound
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_sound(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_sound", 5, 7);
    let ent = edict!(vm, vm.int(PARM0));
    let channel = vm.float_int(PARM1);
    let sample = vm.string(PARM2);
    let (volume, attenuation) = (vm.float(PARM3), vm.float(PARM4));
    if !audible(vm, c"VM_CL_sound", volume, attenuation) {
        return;
    }
    let pitch = if vm.argc() < 6 { 0.0 } else { vm.float(PARM5) };
    // CHANNELFLAG_RELIABLE, _FORCELOOP, _PAUSED, _FULLVOLUME: the others are not for programs
    let flags = if vm.argc() < 7 { 0 } else { vm.float_int(PARM6) & (1 | 2 | 8 | 16) };
    // a time and not a position, as the program may not know when it hears of a sound
    let started = *global!(vm, sound_starttime);
    let position = if started != 0.0 { ((*env().cl).time - started as f64) as f32 } else { 0.0 };
    if !(-128..=127).contains(&channel) {
        warning!(vm, c"VM_CL_sound: channel must be in range 0-127\n");
        return;
    }
    let number = MAX_EDICTS as c_int + vm.num_for(ent);
    let mut origin = [0.0; 3];
    (env().sound_origin)(number, origin.as_mut_ptr());
    let speed = if pitch > 0.0 { pitch * 0.01 } else { 1.0 };
    (env().start_sound_at)(number, channel, (env().find_sound)(sample), origin.as_mut_ptr(), volume, attenuation, position, flags, speed);
}

/// #483 void(vector origin, string sample, float volume, float attenuation) pointsound
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_pointsound(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_pointsound", 4);
    let mut origin = vm.vector(PARM0);
    let sample = vm.string(PARM1);
    let (volume, attenuation) = (vm.float(PARM2), vm.float(PARM3));
    if audible(vm, c"VM_CL_pointsound", volume, attenuation) {
        // the program's world makes it
        (env().start_sound)(MAX_EDICTS as c_int, 0, (env().find_sound)(sample), origin.as_mut_ptr(), volume, attenuation);
    }
}

/// CL_ParticleEffect
#[inline(always)]
unsafe fn effect(kind: c_int, count: f32, [from, to]: [&Vec3; 2], [slow, fast]: [&Vec3; 2], color: c_int) {
    (env().effect)(kind, count, from.as_ptr(), to.as_ptr(), slow.as_ptr(), fast.as_ptr(), null_mut(), color);
}
/// the color of a call that may have it as the fifth parameter
#[inline(always)]
unsafe fn color(vm: Vm) -> c_int {
    if vm.argc() >= 5 { vm.float_int(PARM4) } else { 0 }
}

/// #336 void(entity ent, float effectnum, vector start, vector end[, float color]) trailparticles
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_trailparticles(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_trailparticles", 4, 5);
    let ent = edict!(vm, vm.int(PARM0));
    let kind = vm.float_int(PARM1);
    if kind < 0 {
        return;
    }
    let (start, end) = (vm.vector(PARM2), vm.vector(PARM3));
    let velocity = get3(field!(vm, ent, velocity));
    let v = velocity.as_ptr();
    (env().trail)(kind, 1.0, start.as_ptr(), end.as_ptr(), v, v, null_mut(), color(vm), true, true, null_mut(), null_mut(), 1.0);
}

/// #337 void(float effectnum, vector origin[, vector dir, float count, float color]) pointparticles
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_pointparticles(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_pointparticles", 4, 5);
    let kind = vm.float_int(PARM0);
    if kind < 0 {
        return;
    }
    let (origin, velocity) = (vm.vector(PARM1), vm.vector(PARM2));
    effect(kind, vm.float(PARM3), [&origin; 2], [&velocity; 2], color(vm));
}

/// #502 void(float effectnum, entity own, vector origin_from, vector origin_to, vector dir_from, vector dir_to, float count[, float extflags]) boxparticles
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_boxparticles(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_boxparticles", 7, 8);
    let kind = vm.float_int(PARM0);
    if kind < 0 {
        return;
    }
    let [from, to, slow, fast] = [vm.vector(PARM2), vm.vector(PARM3), vm.vector(PARM4), vm.vector(PARM5)];
    let count = vm.float(PARM6);
    let flags = if vm.argc() >= 8 { vm.float_int(PARM7) } else { 0 };

    let (mut tintmins, mut tintmaxs, mut fade) = ([1.0f32; 4], [1.0f32; 4], 1.0);
    if flags & 1 != 0 {
        tintmins[3] = *global!(vm, particles_alphamin);
        tintmaxs[3] = *global!(vm, particles_alphamax);
    }
    if flags & 2 != 0 {
        set3(tintmins.as_mut_ptr(), get3(global!(vm, particles_colormin)));
        set3(tintmaxs.as_mut_ptr(), get3(global!(vm, particles_colormax)));
    }
    if flags & 4 != 0 {
        fade = *global!(vm, particles_fade);
    }
    let draw = if flags & 128 != 0 { env().trail } else { env().particle_box };
    draw(kind, count, from.as_ptr(), to.as_ptr(), slow.as_ptr(), fast.as_ptr(), null_mut(), 0, true, true, tintmins.as_mut_ptr(), tintmaxs.as_mut_ptr(), fade);
}

const ZERO: Vec3 = [0.0; 3];

/// the numbers of the effects, EFFECT_TE_* of cl_particles.h
#[derive(Clone, Copy)]
#[repr(i32)]
enum Te {
    Gunshot = 1,
    GunshotQuad,
    Spike,
    SpikeQuad,
    SuperSpike,
    SuperSpikeQuad,
    WizSpike,
    KnightSpike,
    Explosion,
    ExplosionQuad,
    TarExplosion,
    Teleport,
    LavaSplash,
    SmallFlash,
    FlameJet,
    Blood = 17,
    Spark,
    PlasmaBurn,
}

/// CL_FindNonSolidLocation: a place near `pos` that isn't within a wall
#[inline(always)]
unsafe fn nonsolid(pos: Vec3, radius: f32) -> Vec3 {
    let mut out = ZERO;
    (env().nonsolid)(pos.as_ptr(), out.as_mut_ptr(), radius);
    out
}
/// S_StartSound from no entity
unsafe fn play(sound: *mut sfx_t, mut pos: Vec3) {
    (env().start_sound)(-1, 0, sound, pos.as_mut_ptr(), 1.0, 1.0);
}
/// a tink, or one time out of five a ricochet
unsafe fn ricochet(tink: Vec3, pos: Vec3) {
    let cl = &*env().cl;
    if rand() % 5 != 0 {
        return play(cl.sfx_tink1, tink);
    }
    let sound = match rand() & 3 {
        1 => cl.sfx_ric1,
        2 => cl.sfx_ric2,
        _ => cl.sfx_ric3,
    };
    play(sound, pos);
}
/// one of effect `kind` that doesn't move, where `radius` around the first parameter has room; returns that parameter and
/// where it is
#[inline(always)]
unsafe fn at_point(vm: Vm, kind: Te, radius: f32) -> [Vec3; 2] {
    let pos = vm.vector(PARM0);
    let free = nonsolid(pos, radius);
    effect(kind as c_int, 1.0, [&free; 2], [&ZERO; 2], 0);
    [pos, free]
}
/// CL_AllocLightFlash
#[inline(always)]
unsafe fn flash(pos: Vec3, radius: f32, [r, g, b]: Vec3, decay: f32, lifetime: f32, ambient: f32) {
    (env().lightflash)(null_mut(), &mut translation(pos), radius, r, g, b, decay, lifetime, null_mut(), -1, 1, 1.0, 0.25, ambient, 1.0, 1.0, LIGHTFLAGS);
}

/// The builtins of an effect with one parameter, where: `effect` radius, then what else it does with [where, where it is].
macro_rules! te {
    ($($doc:literal $name:ident $c:literal $kind:ident $radius:literal $then:expr;)*) => {$(
        #[doc = $doc]
        ///
        /// # Safety
        /// Called as a builtin.
        #[no_mangle]
        pub unsafe extern "C" fn $name(prog: *mut Prog) {
            let vm = Vm(prog);
            parms!(vm, $c, 1);
            let then: unsafe fn([Vec3; 2]) = $then;
            then(at_point(vm, Te::$kind, $radius));
        }
    )*};
}
te! {
    "#412 void(vector org) te_gunshotquad" xrs_clvm2_te_gunshotquad "VM_CL_te_gunshotquad" GunshotQuad 4.0
        |[_, at]| if (*env().ric_gunshot).integer >= 2 { ricochet(at, at) };
    "#413 void(vector org) te_spikequad" xrs_clvm2_te_spikequad "VM_CL_te_spikequad" SpikeQuad 4.0 |[_, at]| ricochet(at, at);
    // (this one has the tink where it was asked for)
    "#414 void(vector org) te_superspikequad" xrs_clvm2_te_superspikequad "VM_CL_te_superspikequad" SuperSpikeQuad 4.0 |[pos, at]| ricochet(pos, at);
    "#415 void(vector org) te_explosionquad" xrs_clvm2_te_explosionquad "VM_CL_te_explosionquad" ExplosionQuad 10.0 |[_, at]| play((*env().cl).sfx_r_exp3, at);
    "#416 void(vector org) te_smallflash" xrs_clvm2_te_smallflash "VM_CL_te_smallflash" SmallFlash 10.0 |_| {};
    "#418 void(vector org) te_gunshot" xrs_clvm2_te_gunshot "VM_CL_te_gunshot" Gunshot 4.0
        |[_, at]| if matches!((*env().ric_gunshot).integer, 1 | 3) { ricochet(at, at) };
    "#419 void(vector org) te_spike" xrs_clvm2_te_spike "VM_CL_te_spike" Spike 4.0 |[_, at]| ricochet(at, at);
    "#420 void(vector org) te_superspike" xrs_clvm2_te_superspike "VM_CL_te_superspike" SuperSpike 4.0 |[_, at]| ricochet(at, at);
    "#421 void(vector org) te_explosion" xrs_clvm2_te_explosion "VM_CL_te_explosion" Explosion 10.0 |[_, at]| play((*env().cl).sfx_r_exp3, at);
    "#422 void(vector org) te_tarexplosion" xrs_clvm2_te_tarexplosion "VM_CL_te_tarexplosion" TarExplosion 10.0 |[_, at]| play((*env().cl).sfx_r_exp3, at);
    "#423 void(vector org) te_wizspike" xrs_clvm2_te_wizspike "VM_CL_te_wizspike" WizSpike 4.0 |[_, at]| play((*env().cl).sfx_wizhit, at);
    "#424 void(vector org) te_knightspike" xrs_clvm2_te_knightspike "VM_CL_te_knightspike" KnightSpike 4.0 |[_, at]| play((*env().cl).sfx_knighthit, at);
    "#433 void(vector org) te_plasmaburn" xrs_clvm2_te_plasmaburn "VM_CL_te_plasmaburn" PlasmaBurn 4.0 |_| {};
}

/// effects without a look at the walls
macro_rules! te_exactly {
    ($($doc:literal $name:ident $c:literal $kind:ident;)*) => {$(
        #[doc = $doc]
        ///
        /// # Safety
        /// Called as a builtin.
        #[no_mangle]
        pub unsafe extern "C" fn $name(prog: *mut Prog) {
            let vm = Vm(prog);
            parms!(vm, $c, 1);
            effect(Te::$kind as c_int, 1.0, [&vm.vector(PARM0); 2], [&ZERO; 2], 0);
        }
    )*};
}
te_exactly! {
    "#425 void(vector org) te_lavasplash" xrs_clvm2_te_lavasplash "VM_CL_te_lavasplash" LavaSplash;
    "#426 void(vector org) te_teleport" xrs_clvm2_te_teleport "VM_CL_te_teleport" Teleport;
}

/// some of effect `kind` that move: where, velocity, how many
#[inline(always)]
unsafe fn moving(vm: Vm, kind: Te) {
    let velocity = vm.vector(PARM1);
    let at = nonsolid(vm.vector(PARM0), 4.0);
    effect(kind as c_int, vm.float(PARM2), [&at; 2], [&velocity; 2], 0);
}

/// #405 void(vector org, vector velocity, float howmany) te_blood
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_te_blood(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_te_blood", 3);
    if vm.float(PARM2) < 1.0 {
        return;
    }
    moving(vm, Te::Blood);
}

/// #457 void(vector org, vector velocity, float howmany) te_flamejet
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_te_flamejet(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_te_flamejet", 3);
    if vm.float(PARM2) < 1.0 {
        return;
    }
    moving(vm, Te::FlameJet);
}

/// #411 void(vector org, vector vel, float howmany) te_spark
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_te_spark(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_te_spark", 3);
    moving(vm, Te::Spark);
}

/// #406 void(vector mincorner, vector maxcorner, float explosionspeed, float howmany) te_bloodshower
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_te_bloodshower(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_te_bloodshower", 4);
    let count = vm.float(PARM3);
    if count < 1.0 {
        return;
    }
    let speed = vm.float(PARM2);
    effect(Te::Blood as c_int, count, [&vm.vector(PARM0), &vm.vector(PARM1)], [&[-speed; 3], &[speed; 3]], 0);
}

/// #407 void(vector org, vector color) te_explosionrgb
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_te_explosionrgb(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_te_explosionrgb", 2);
    let at = nonsolid(vm.vector(PARM0), 10.0);
    (env().explosion)(at.as_ptr());
    flash(at, 350.0, vm.vector(PARM1), 700.0, 0.5, 0.25);
}

/// #417 void(vector org, float radius, float lifetime, vector color) te_customflash
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_te_customflash(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_te_customflash", 4);
    let at = nonsolid(vm.vector(PARM0), 4.0);
    let (radius, lifetime) = (vm.float(PARM1), vm.float(PARM2));
    flash(at, radius, vm.vector(PARM3), radius / lifetime, lifetime, 1.0);
}

/// #427 void(vector org, float colorstart, float colorlength) te_explosion2
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_te_explosion2(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_te_explosion2", 3);
    let (start, length) = (vm.float_int(PARM1), vm.float_int(PARM2));
    let at = nonsolid(vm.vector(PARM0), 10.0);
    (env().explosion2)(at.as_ptr(), start, length);
    // The C divides by a length of 0 and reads outside the palette: here that is one color, and numbers wrap, as for the
    // particles.
    let i = rand().checked_rem(length).unwrap_or(0).wrapping_add(start);
    let color = (*env().palette)[i as u8 as usize].map(|c| c as f32 * (2.0 / 255.0));
    flash(at, 350.0, color, 700.0, 0.5, 0.25);
    play((*env().cl).sfx_r_exp3, at);
}

/// a beam of an entity: its number, from, to
#[inline(always)]
unsafe fn beam(vm: Vm, model: *mut model_t, lightning: bool) {
    let (mut start, mut end) = (vm.vector(PARM1), vm.vector(PARM2));
    let ent = edict!(vm, vm.int(PARM0));
    (env().beam)(vm.num_for(ent), start.as_mut_ptr(), end.as_mut_ptr(), model, lightning as c_int);
}
macro_rules! te_beam {
    ($($doc:literal $name:ident $c:literal $model:ident $lightning:literal;)*) => {$(
        #[doc = $doc]
        ///
        /// # Safety
        /// Called as a builtin.
        #[no_mangle]
        pub unsafe extern "C" fn $name(prog: *mut Prog) {
            let vm = Vm(prog);
            parms!(vm, $c, 3);
            beam(vm, (*env().cl).$model, $lightning);
        }
    )*};
}
te_beam! {
    "#428 void(entity own, vector start, vector end) te_lightning1" xrs_clvm2_te_lightning1 "VM_CL_te_lightning1" model_bolt true;
    "#429 void(entity own, vector start, vector end) te_lightning2" xrs_clvm2_te_lightning2 "VM_CL_te_lightning2" model_bolt2 true;
    "#430 void(entity own, vector start, vector end) te_lightning3" xrs_clvm2_te_lightning3 "VM_CL_te_lightning3" model_bolt3 false;
    "#431 void(entity own, vector start, vector end) te_beam" xrs_clvm2_te_beam "VM_CL_te_beam" model_beam false;
}
