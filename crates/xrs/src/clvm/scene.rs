// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c and csprogs.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! From the entities of the program to those the renderer draws: addentities, addentity (CSQC_Think, CSQC_Predraw and
//! CSQC_AddRenderEdict).
//!
//! addentities goes over all edicts every frame. Most do nothing, so most of its time is waiting for memory: it reads
//! only what it needs, well ahead.

use super::tags::tag_matrix;
use super::vm::*;
use crate::clents::xrs_ent_update_render;
use crate::sys::{entity_render_t, prvm_edict_t};
use core::ffi::c_int;
use core::mem::size_of;
use core::ptr::null_mut;

const RF_VIEWMODEL: c_int = 1;
const RF_EXTERNALMODEL: c_int = 2;
const RF_DEPTHHACK: c_int = 4;
const RF_ADDITIVE: c_int = 8;
const RF_USETRANSPARENTOFFSET: c_int = 64;
const RF_WORLDOBJECT: c_int = 128;
const RF_FULLBRIGHT: c_int = 256;
const RF_NOSHADOW: c_int = 512;
const RF_MODELLIGHT: c_int = 4096;
const RF_DYNAMICMODELLIGHT: c_int = 8192;

const RENDER_VIEWMODEL: c_int = 4;
const RENDER_EXTERIORMODEL: c_int = 8;
const RENDER_WORLDOBJECT: c_int = 64;
const RENDER_CUSTOMIZEDMODELLIGHT: c_int = 4096;
const RENDER_SHADOW: c_int = 65536;
const RENDER_LIGHT: c_int = 131072;
const RENDER_NOSELFSHADOW: c_int = 262144;
const RENDER_NODEPTHTEST: c_int = 1048576;
const RENDER_ADDITIVE: c_int = 2097152;
const RENDER_DOUBLESIDED: c_int = 4194304;
const RENDER_DYNAMICMODELLIGHT: c_int = 8388608;

const EF_ADDITIVE: c_int = 32;
const EF_FULLBRIGHT: c_int = 512;
const EF_NOSHADOW: c_int = 4096;
const EF_NODEPTHTEST: c_int = 8192;
const EF_DOUBLESIDED: c_int = 32768;
const EF_NOSELFSHADOW: c_int = 65536;
const EF_DYNAMICMODELLIGHT: c_int = 131072;

const PROTOCOL_NEHAHRAMOVIE: c_int = 10;

/// `flags`, in the terms of the renderer
#[inline(always)]
fn translate(flags: c_int, table: &[(c_int, c_int)]) -> c_int {
    table.iter().fold(0, |out, &(from, to)| if flags & from != 0 { out | to } else { out })
}

/// the RENDER_ flags of an entity (all but RENDER_CUSTOMIZEDMODELLIGHT)
#[inline(always)]
unsafe fn render_flags(renderflags: c_int, effects: c_int, alpha: f32) -> c_int {
    let mut flags = 0;
    if renderflags != 0 {
        flags = translate(
            renderflags,
            &[
                (RF_VIEWMODEL, RENDER_VIEWMODEL | RENDER_NODEPTHTEST),
                (RF_EXTERNALMODEL, RENDER_EXTERIORMODEL),
                (RF_WORLDOBJECT, RENDER_WORLDOBJECT),
                (RF_DEPTHHACK, RENDER_NODEPTHTEST),
                (RF_ADDITIVE, RENDER_ADDITIVE),
                (RF_DYNAMICMODELLIGHT, RENDER_DYNAMICMODELLIGHT),
            ],
        );
    }
    if !on(env().r_fullbright) && effects & EF_FULLBRIGHT == 0 && renderflags & RF_FULLBRIGHT == 0 {
        flags |= RENDER_LIGHT;
    }
    // the player's own shadow is hidden during intermission and in the Nehahra movie
    let own_shadow = || (*env().cl).intermission == 0 && *env().protocol != PROTOCOL_NEHAHRAMOVIE && !on(env().cl_noplayershadow);
    if effects & (EF_NOSHADOW | EF_ADDITIVE | EF_NODEPTHTEST) == 0 && alpha >= 1.0 && renderflags & (RF_NOSHADOW | RF_VIEWMODEL) == 0 && (renderflags & RF_EXTERNALMODEL == 0 || own_shadow()) {
        flags |= RENDER_SHADOW;
    }
    if renderflags & RF_VIEWMODEL != 0 {
        flags |= RENDER_NOSELFSHADOW;
    }
    if effects != 0 {
        flags |= translate(
            effects,
            &[
                (EF_NOSELFSHADOW, RENDER_NOSELFSHADOW),
                (EF_NODEPTHTEST, RENDER_NODEPTHTEST),
                (EF_ADDITIVE, RENDER_ADDITIVE),
                (EF_DOUBLESIDED, RENDER_DOUBLESIDED),
                (EF_DYNAMICMODELLIGHT, RENDER_DYNAMICMODELLIGHT),
            ],
        );
    }
    flags
}

/// CL_SetEntityColormapColors for the colormap field of an edict: a player's colors, or colors themselves
#[inline(always)]
unsafe fn colormap(field: c_int) -> (Vec3, Vec3) {
    let cl = env().cl;
    let c = if field <= 0 {
        -1
    } else if field <= (*cl).maxclients && !(*cl).scores.is_null() {
        (*(*cl).scores.add(field as usize - 1)).colors as c_int
    } else {
        field
    };
    if c < 0 {
        return ([0.0; 3], [0.0; 3]);
    }
    let color = |c: [u8; 3]| c.map(|c| c as f32 * (1.0 / 255.0));
    (color((*env().pantscolormap)[(c & 15) as usize]), color((*env().shirtcolormap)[(c >> 4 & 15) as usize]))
}

/// a color to multiply with; 0 0 0 is one that isn't set
#[inline(always)]
fn colormod(c: Vec3) -> Vec3 {
    if c[0] * c[0] + c[1] * c[1] + c[2] * c[2] == 0.0 {
        [1.0; 3]
    } else {
        c
    }
}

/// CSQC_AddRenderEdict: `edictnum` is the slot the entity keeps from frame to frame, 0 for a temporary one. False if it
/// has no model or there is no room.
unsafe fn add_render_edict(ed: *mut prvm_edict_t, edictnum: usize) -> bool {
    let env = env();
    let (vm, cl) = (Vm(env.prog), env.cl);
    let model = model_of(ed);
    if model.is_null() {
        return false;
    }
    let ent: *mut entity_render_t = if edictnum != 0 {
        if *env.numentities >= *env.maxentities {
            return false;
        }
        let ent = (*cl).csqcrenderentities.add(edictnum);
        *(*env.entities).offset(*env.numentities as isize) = ent;
        *env.numentities += 1;
        (*ent).entitynumber = (edictnum + MAX_EDICTS) as c_int;
        *(*cl).csqcrenderentities_drawn.add(edictnum) = 1;
        // (its shadertime was set when the edict was spawned)
        (*ent).effects = 0;
        (*ent).flags = 0;
        (*ent).allowdecals = 1;
        ent
    } else {
        let ent = (env.new_temp_entity)(0.0);
        if ent.is_null() {
            return false;
        }
        ent
    };

    (*ent).userwavefunc_param = [*field!(vm, ed, userwavefunc_param0), *field!(vm, ed, userwavefunc_param1), *field!(vm, ed, userwavefunc_param2), *field!(vm, ed, userwavefunc_param3)];
    (*ent).model = model;
    (*ent).skinnum = float_to_int(*field!(vm, ed, skin));
    let mut effects = (*ent).effects | (*model).effects as c_int;
    let own = *field!(vm, ed, effects);
    if own != 0.0 {
        effects |= float_to_int(own);
    }
    (*ent).effects = effects;
    let renderflags = float_to_int(*field!(vm, ed, renderflags));
    let alpha = *field!(vm, ed, alpha);
    let alpha = if alpha == 0.0 { 1.0 } else { alpha };
    (*ent).alpha = alpha;
    (*ent).colormod = colormod(get3(field!(vm, ed, colormod)));
    (*ent).glowmod = colormod(get3(field!(vm, ed, glowmod)));

    // (the scale of the entity is that of the matrix: xrs_ent_update_render)
    let placed = tag_matrix(vm, ed, 0);
    *(&raw mut (*ent).matrix).cast() = placed.matrix;
    (*ent).custommodellight_origin = placed.shading_origin;

    let shadertime = *field!(vm, ed, shadertime);
    if shadertime != 0.0 {
        (*ent).shadertime = shadertime as f64;
    }
    if renderflags & RF_USETRANSPARENTOFFSET != 0 {
        (*ent).transparent_offset = *global!(vm, transparent_offset);
    }
    let mut flags = (*ent).flags & !(RENDER_SHADOW | RENDER_LIGHT | RENDER_NOSELFSHADOW) | render_flags(renderflags, effects, alpha);
    if renderflags & RF_MODELLIGHT != 0 {
        (*ent).custommodellight_ambient = get3(field!(vm, ed, modellight_ambient));
        (*ent).custommodellight_diffuse = get3(field!(vm, ed, modellight_diffuse));
        (*ent).custommodellight_lightdir = get3(field!(vm, ed, modellight_dir));
        flags |= RENDER_CUSTOMIZEDMODELLIGHT;
    }
    (*ent).flags = flags;
    ((*ent).colormap_pantscolor, (*ent).colormap_shirtcolor) = colormap(float_to_int(*field!(vm, ed, colormap)));

    // the animation: the edict's private part and the render entity get the same, so it's computed once (but with
    // developer_extra it complains about missing frames each time)
    let p = (*ed).priv_.server;
    if on(env.developer_extra) {
        update_animation(vm, ed, model);
        (*ent).framegroupblend = (*p).framegroupblend;
        (env.update_render_entity)(ent);
        (*ent).frameblend = (*p).frameblend;
    } else {
        let blend = framegroupblend(vm, ed);
        (*p).framegroupblend = blend;
        (*ent).framegroupblend = blend;
        xrs_ent_update_render(ent, (*cl).time, blend_flags());
        (*p).frameblend = (*ent).frameblend;
        update_skeleton(vm, ed, model);
    }
    (*ent).skeleton = if (*p).skeleton.relativetransforms.is_null() { null_mut() } else { &raw mut (*p).skeleton };
    true
}

/// CSQC_Think
#[inline(always)]
unsafe fn think(vm: Vm, ed: *mut prvm_edict_t) {
    let function = *field!(vm, ed, think).cast::<c_int>();
    if function == 0 {
        return;
    }
    let nextthink = field!(vm, ed, nextthink);
    if *nextthink != 0.0 && *nextthink <= *global!(vm, time) {
        *nextthink = 0.0;
        vm.call_with_self(ed, function, c"CSQC_Think: NULL function\n");
    }
}

/// CSQC_Predraw
#[inline(always)]
unsafe fn predraw(vm: Vm, ed: *mut prvm_edict_t) {
    let function = *field!(vm, ed, predraw).cast::<c_int>();
    if function != 0 {
        vm.call_with_self(ed, function, c"CSQC_Predraw: NULL function\n");
    }
}

/// takes the time since `start` out of what the profiler counts for CSQC_UpdateView
unsafe fn dont_count(vm: Vm, start: f64) {
    let mut t = (env().dirtytime)() - start;
    if !(0.0..1800.0).contains(&t) && !t.is_nan() {
        t = 0.0;
    }
    (*(*vm.0).functions.offset((*vm.0).funcoffsets.CSQC_UpdateView as isize)).totaltime -= t;
}

/// how many edicts ahead to read: their fields, and the render entities of those that are likely drawn
const AHEAD: usize = 8;
const AHEAD_DRAWN: usize = 3;

/// The few places in the fields of an edict to read ahead, so that all of `offsets` are in the cache: they are usually
/// close together (prvm_fieldorder.c), and then this is two places, in one or two lines.
fn places(mut offsets: [i32; 4]) -> ([isize; 8], usize) {
    const LINE: i32 = 64 / size_of::<f32>() as i32;
    offsets.sort_unstable();
    let (mut out, mut n) = ([0; 8], 0);
    let mut i = 0;
    while i < offsets.len() {
        let first = offsets[i];
        let mut last = first;
        while i < offsets.len() && offsets[i] - first < LINE {
            last = offsets[i];
            i += 1;
        }
        out[n] = first as isize;
        n += 1;
        if last != first {
            out[n] = last as isize;
            n += 1;
        }
    }
    (out, n)
}

/// #301 void(float mask) addentities (EXT_CSQC)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_addentities(prog: *mut Prog) {
    let start = (env().dirtytime)();
    let (vm, cl) = (Vm(prog), env().cl);
    // think, predraw and the drawing itself are the client program's, whoever calls
    let client = Vm(env().prog);
    parms!(vm, "VM_CL_R_AddEntities", 1);
    let drawmask = vm.float_int(PARM0);
    (env().relink)(drawmask);

    *global!(vm, time) = (*cl).time as f32;
    let offsets = &(*prog).fieldoffsets;
    let (places, count) = places([offsets.think, offsets.nextthink, offsets.predraw, offsets.drawmask]);
    let mut i = 1;
    // (everything is read again after a call: QuakeC can spawn, which can move the fields and the render entities)
    while (i as c_int) < (*prog).num_edicts {
        let drawn = (*cl).csqcrenderentities_drawn;
        // the slot is free unless it's drawn again now
        if *drawn.add(i) != 0 {
            *drawn.add(i) = 0;
            (*(*cl).csqcrenderentities.add(i)).entitynumber = 0;
        }
        let ed = (*prog).edicts.add(i);
        if ((i + AHEAD) as c_int) < (*prog).num_edicts {
            let fields = (*ed.add(AHEAD)).fields.fp;
            for &place in &places[..count] {
                prefetch(fields.wrapping_offset(place));
            }
            if *drawn.add(i + AHEAD_DRAWN) != 0 {
                let ent = (*cl).csqcrenderentities.add(i + AHEAD_DRAWN) as *const u8;
                for line in 0..8 {
                    prefetch(ent.add(line * 64));
                }
            }
        }
        i += 1;
        if (*ed).free {
            continue;
        }
        think(client, ed);
        if (*ed).free {
            continue;
        }
        // (for RF_USEAXIS predraw sets v_forward, v_right and v_up, which add_render_edict takes)
        predraw(client, ed);
        if (*ed).free || float_to_int(*field!(vm, ed, drawmask)) & drawmask == 0 {
            continue;
        }
        add_render_edict(ed, i - 1);
    }
    dont_count(vm, start);
}

/// #302 void(entity ent) addentity (EXT_CSQC)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_addentity(prog: *mut Prog) {
    let start = (env().dirtytime)();
    let vm = Vm(prog);
    parms!(vm, "VM_CL_R_AddEntity", 1);
    add_render_edict(edict!(vm, vm.int(PARM0)), 0);
    dont_count(vm, start);
}
