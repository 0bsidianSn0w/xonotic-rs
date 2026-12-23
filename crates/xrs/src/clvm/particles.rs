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

//! DP_CSQC_SPAWNPARTICLE: particles with properties from the particle_* globals, or from a theme they were saved in.

use super::vm::*;
use crate::sys::mempool_t;
use core::ffi::c_int;

/// `vmparticletheme_t`: what CL_NewParticle takes
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub typeindex: u16,
    pub initialized: bool,
    pub blendmode: c_int,
    pub orientation: c_int,
    pub color1: c_int,
    pub color2: c_int,
    pub tex: c_int,
    pub size: f32,
    pub sizeincrease: f32,
    pub alpha: f32,
    pub alphafade: f32,
    pub gravity: f32,
    pub bounce: f32,
    pub airfriction: f32,
    pub liquidfriction: f32,
    pub originjitter: f32,
    pub velocityjitter: f32,
    pub qualityreduction: bool,
    pub lifetime: f32,
    pub stretch: f32,
    pub staincolor1: c_int,
    pub staincolor2: c_int,
    pub staintex: c_int,
    pub stainalpha: f32,
    pub stainsize: f32,
    pub delayspawn: f32,
    pub delaycollision: f32,
    pub angle: f32,
    pub spin: f32,
}
const _: () = assert!(size_of::<Theme>() == 112 && core::mem::offset_of!(Theme, spin) == 108);

/// `vmparticlespawner_t`
#[repr(C)]
pub struct Spawner {
    pub pool: *mut mempool_t,
    pub initialized: bool,
    pub verified: bool,
    pub themes: *mut Theme,
    pub max_themes: c_int,
}
const _: () = assert!(size_of::<Spawner>() == 32 || size_of::<usize>() != 8);

/// VM_ResetParticleTheme: `theme` with the default values. (stainalpha and stainsize stay, as in the C.)
fn reset(theme: &mut Theme) {
    *theme = Theme {
        // pt_static, PBLEND_ADD, PARTICLE_BILLBOARD
        typeindex: PT_STATIC,
        initialized: true,
        blendmode: PBLEND_ADD,
        orientation: PARTICLE_BILLBOARD,
        color1: 0x808080,
        color2: 0xFFFFFF,
        tex: 63,
        size: 2.0,
        sizeincrease: 0.0,
        alpha: 256.0,
        alphafade: 512.0,
        gravity: 0.0,
        bounce: 0.0,
        airfriction: 1.0,
        liquidfriction: 4.0,
        originjitter: 0.0,
        velocityjitter: 0.0,
        qualityreduction: false,
        lifetime: 4.0,
        stretch: 1.0,
        staincolor1: -1,
        staincolor2: -1,
        staintex: -1,
        delayspawn: 0.0,
        delaycollision: 0.0,
        angle: 0.0,
        spin: 0.0,
        ..*theme
    };
}
const PT_STATIC: u16 = 2;
const PBLEND_ADD: c_int = 1;
const PARTICLE_BILLBOARD: c_int = 0;

/// 0xRRGGBB from a vector of 0 to 255
#[inline(always)]
unsafe fn color(v: *const f32) -> c_int {
    let [r, g, b] = get3(v).map(float_to_int);
    (r << 16).wrapping_add(g << 8).wrapping_add(b)
}
#[inline(always)]
fn vector(color: c_int) -> Vec3 {
    [16, 8, 0].map(|shift| (color >> shift & 0xFF) as f32)
}

/// VM_CL_ParticleThemeFromGlobals; also what a particle without a theme is made of
unsafe fn from_globals(vm: Vm) -> Theme {
    macro_rules! g {
        ($name:ident) => {
            *global!(vm, $name)
        };
    }
    Theme {
        // C's float to unsigned short: the low half of an int
        typeindex: float_to_int(g!(particle_type)) as u16,
        initialized: true,
        blendmode: float_to_int(g!(particle_blendmode)),
        orientation: float_to_int(g!(particle_orientation)),
        color1: color(global!(vm, particle_color1)),
        color2: color(global!(vm, particle_color2)),
        tex: float_to_int(g!(particle_tex)),
        size: g!(particle_size),
        sizeincrease: g!(particle_sizeincrease),
        alpha: g!(particle_alpha) * 256.0,
        alphafade: g!(particle_alphafade) * 256.0,
        gravity: g!(particle_gravity),
        bounce: g!(particle_bounce),
        airfriction: g!(particle_airfriction),
        liquidfriction: g!(particle_liquidfriction),
        originjitter: g!(particle_originjitter),
        velocityjitter: g!(particle_velocityjitter),
        qualityreduction: g!(particle_qualityreduction) != 0.0,
        lifetime: g!(particle_time),
        stretch: g!(particle_stretch),
        staincolor1: color(global!(vm, particle_staincolor1)),
        staincolor2: color(global!(vm, particle_staincolor2)),
        staintex: float_to_int(g!(particle_staintex)),
        stainalpha: g!(particle_stainalpha) * 256.0,
        stainsize: g!(particle_stainsize),
        delayspawn: g!(particle_delayspawn),
        delaycollision: g!(particle_delaycollision),
        angle: g!(particle_angle),
        spin: g!(particle_spin),
    }
}

/// VM_CL_ParticleThemeToGlobals
unsafe fn to_globals(vm: Vm, t: &Theme) {
    macro_rules! g {
        ($($name:ident = $value:expr;)*) => {
            $(*global!(vm, $name) = $value;)*
        };
    }
    g! {
        particle_type = t.typeindex as f32;
        particle_blendmode = t.blendmode as f32;
        particle_orientation = t.orientation as f32;
        particle_tex = t.tex as f32;
        particle_size = t.size;
        particle_sizeincrease = t.sizeincrease;
        particle_alpha = t.alpha / 256.0;
        particle_alphafade = t.alphafade / 256.0;
        particle_time = t.lifetime;
        particle_gravity = t.gravity;
        particle_bounce = t.bounce;
        particle_airfriction = t.airfriction;
        particle_liquidfriction = t.liquidfriction;
        particle_originjitter = t.originjitter;
        particle_velocityjitter = t.velocityjitter;
        particle_qualityreduction = t.qualityreduction as u8 as f32;
        particle_stretch = t.stretch;
        particle_staintex = t.staintex as f32;
        particle_stainalpha = t.stainalpha / 256.0;
        particle_stainsize = t.stainsize;
        particle_delayspawn = t.delayspawn;
        particle_delaycollision = t.delaycollision;
        particle_angle = t.angle;
        particle_spin = t.spin;
    }
    set3(global!(vm, particle_color1), vector(t.color1));
    set3(global!(vm, particle_color2), vector(t.color2));
    set3(global!(vm, particle_staincolor1), vector(t.staincolor1));
    set3(global!(vm, particle_staincolor2), vector(t.staincolor2));
}

/// all themes; none if the program didn't call initparticlespawner
unsafe fn themes<'a>() -> Option<&'a mut [Theme]> {
    let s = &*env().spawner;
    s.verified.then(|| core::slice::from_raw_parts_mut(s.themes, s.max_themes as usize))
}

/// float(float max_themes) initparticlespawner
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_initparticlespawner(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_InitParticleSpawner", 0, 1);
    (env().spawner_init)(prog, vm.float_int(PARM0));
    let themes = themes();
    vm.return_float(themes.is_some() as u8 as f32);
    if let Some([first, ..]) = themes {
        reset(first);
    }
}

/// void() resetparticle
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_resetparticle(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ResetParticle", 0);
    match themes() {
        Some(themes) => to_globals(vm, &themes[0]),
        None => warning!(vm, c"VM_CL_ResetParticle: particle spawner not initialized\n"),
    }
}

/// void(float themenum) particletheme
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_particletheme(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ParticleTheme", 1);
    let Some(themes) = themes() else {
        warning!(vm, c"VM_CL_ParticleTheme: particle spawner not initialized\n");
        return;
    };
    let num = vm.float_int(PARM0);
    let theme = match themes.get(num as usize) {
        None => {
            warning!(vm, c"VM_CL_ParticleTheme: bad theme number %i\n", num);
            &themes[0]
        }
        Some(t) if !t.initialized => {
            warning!(vm, c"VM_CL_ParticleTheme: theme #%i not exists\n", num);
            &themes[0]
        }
        Some(t) => t,
    };
    to_globals(vm, theme);
}

/// float() saveparticletheme, void(float themenum) updateparticletheme
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_particlethemesave(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ParticleThemeSave", 0, 1);
    let Some(themes) = themes() else {
        warning!(vm, c"VM_CL_ParticleThemeSave: particle spawner not initialized\n");
        return;
    };
    if vm.argc() < 1 {
        let Some(free) = themes.iter().position(|t| !t.initialized) else {
            if themes.len() == 2048 {
                warning!(vm, c"VM_CL_ParticleThemeSave: no free theme slots\n");
            } else {
                warning!(vm, c"VM_CL_ParticleThemeSave: no free theme slots, try initparticlespawner() with highter max_themes\n");
            }
            vm.return_float(-1.0);
            return;
        };
        themes[free] = from_globals(vm);
        vm.return_float(free as f32);
        return;
    }
    let num = vm.float_int(PARM0);
    match themes.get_mut(num as usize) {
        Some(theme) => *theme = from_globals(vm),
        None => warning!(vm, c"VM_CL_ParticleThemeSave: bad theme number %i\n", num),
    }
}

/// void(float themenum) freeparticletheme
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_particlethemefree(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ParticleThemeFree", 1);
    let Some(themes) = themes() else {
        warning!(vm, c"VM_CL_ParticleThemeFree: particle spawner not initialized\n");
        return;
    };
    let num = vm.float_int(PARM0);
    match themes.get_mut(num as usize) {
        // the first one has the default values
        Some(theme) if num != 0 => {
            if theme.initialized {
                reset(theme);
                theme.initialized = false;
            } else {
                warning!(vm, c"VM_CL_ParticleThemeFree: theme #%i already freed\n", num);
                to_globals(vm, &themes[0]);
            }
        }
        _ => warning!(vm, c"VM_CL_ParticleThemeFree: bad theme number %i\n", num),
    }
}

/// float(vector org, vector dir, [float theme]) particle: 1, or 0 if it failed
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_spawnparticle(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_SpawnParticle", 2, 3);
    let Some(themes) = themes() else {
        warning!(vm, c"VM_CL_SpawnParticle: particle spawner not initialized\n");
        vm.return_float(0.0);
        return;
    };
    let globals;
    let theme = if vm.argc() < 3 {
        globals = from_globals(vm);
        &globals
    } else {
        let num = vm.float_int(PARM2);
        match themes.get(num as usize) {
            Some(theme) if num != 0 => theme,
            _ => {
                warning!(vm, c"VM_CL_SpawnParticle: bad theme number %i\n", num);
                vm.return_float(0.0);
                return;
            }
        }
    };
    let delay = if theme.delayspawn != 0.0 { &raw const theme.delayspawn } else { core::ptr::null() };
    let (org, dir) = (vm.vector(PARM0), vm.vector(PARM1));
    vm.return_float((env().new_particle)(theme, org.as_ptr(), dir.as_ptr(), delay) as u8 as f32);
}

/// float(vector org, vector dir, float spawndelay, float collisiondelay, [float theme]) delayedparticle: always 0
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_delayedparticle(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_SpawnParticleDelayed", 4, 5);
    let Some(themes) = themes() else {
        warning!(vm, c"VM_CL_SpawnParticleDelayed: particle spawner not initialized\n");
        vm.return_float(0.0);
        return;
    };
    let globals;
    let theme = if vm.argc() < 5 {
        globals = from_globals(vm);
        &globals
    } else {
        let num = vm.float_int(PARM4);
        match themes.get(num as usize) {
            Some(theme) if num != 0 => theme,
            _ => {
                warning!(vm, c"VM_CL_SpawnParticleDelayed: bad theme number %i\n", num);
                vm.return_float(0.0);
                return;
            }
        }
    };
    let (org, dir, delay) = (vm.vector(PARM0), vm.vector(PARM1), vm.float(PARM2));
    (env().new_particle)(theme, org.as_ptr(), dir.as_ptr(), &delay);
    vm.return_float(0.0);
}
