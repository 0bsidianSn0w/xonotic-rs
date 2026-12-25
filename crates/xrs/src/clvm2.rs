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

//! The builtins of the client's QuakeC program (CSQC) that `clvm` doesn't have, and those for drawing that the menu's
//! program has too.
//!
//! - `vm`: the engine's table `xrs_clvm2_env`, strings and errors of a program
//! - `draw`: pictures, text, fonts, filled rectangles
//! - `view`: setproperty, getproperty, the scene and its lights, between the screen and the world
//! - `entities`: origin, size and model of entities, makestatic, copyentity, runstandardplayerphysics
//! - `traces`: traceline and so on, contents, light, checkpvs
//! - `walk`: walkmove
//! - `message`: getstat*, getplayerkeyvalue, ReadByte and so on
//! - `effects`: sounds and the te_* effects
//! - `theme`: spawnparticle and its themes
//!
//! As in `clvm` the builtins have the C's signature and the table of builtins points straight at them. Results,
//! messages, calls of the engine and their order are the same as the C's. Programs come from servers: every number that
//! picks something is checked. Errors leave by longjmp, so nothing here holds anything to drop when it calls the engine
//! (but for a JPEG that was cut off, during whose decoding there are no errors of that kind).
//!
//! What stays in C: builtins that only hand their parameters on (iscachedpic, freepic, drawline, drawresetcliparea, spawn,
//! particleeffectnum, setpause, setcursormode, setsensitivityscale, registercmd, effect, ambientsound, particle,
//! te_particlecube, te_particlerain, te_particlesnow, RotateMoves, loadcubemap, serverkey), and those that `clvm` found
//! to be slower in Rust.

mod draw;
mod effects;
mod entities;
mod message;
mod theme;
mod traces;
mod view;
mod vm;
mod walk;

pub use draw::{xrs_clvm2_drawcharacter, xrs_clvm2_drawcolorcodedstring, xrs_clvm2_drawfill, xrs_clvm2_drawpic, xrs_clvm2_drawrotpic, xrs_clvm2_drawsetcliparea, xrs_clvm2_drawstring, xrs_clvm2_drawsubpic, xrs_clvm2_findfont, xrs_clvm2_getimagesize, xrs_clvm2_loadfont, xrs_clvm2_precache_pic, xrs_clvm2_stringwidth};
pub use effects::{xrs_clvm2_boxparticles, xrs_clvm2_pointparticles, xrs_clvm2_pointsound, xrs_clvm2_sound, xrs_clvm2_te_beam, xrs_clvm2_te_blood, xrs_clvm2_te_bloodshower, xrs_clvm2_te_customflash, xrs_clvm2_te_explosion, xrs_clvm2_te_explosion2, xrs_clvm2_te_explosionquad, xrs_clvm2_te_explosionrgb, xrs_clvm2_te_flamejet, xrs_clvm2_te_gunshot, xrs_clvm2_te_gunshotquad, xrs_clvm2_te_knightspike, xrs_clvm2_te_lavasplash, xrs_clvm2_te_lightning1, xrs_clvm2_te_lightning2, xrs_clvm2_te_lightning3, xrs_clvm2_te_plasmaburn, xrs_clvm2_te_smallflash, xrs_clvm2_te_spark, xrs_clvm2_te_spike, xrs_clvm2_te_spikequad, xrs_clvm2_te_superspike, xrs_clvm2_te_superspikequad, xrs_clvm2_te_tarexplosion, xrs_clvm2_te_teleport, xrs_clvm2_te_wizspike, xrs_clvm2_trailparticles};
pub use entities::{xrs_clvm2_copyentity, xrs_clvm2_makestatic, xrs_clvm2_makevectors, xrs_clvm2_modelnameforindex, xrs_clvm2_precache_model, xrs_clvm2_runplayerphysics, xrs_clvm2_setmodel, xrs_clvm2_setmodelindex, xrs_clvm2_setorigin, xrs_clvm2_setsize};
pub use message::{xrs_clvm2_getplayerkey, xrs_clvm2_getstatf, xrs_clvm2_getstati, xrs_clvm2_getstats, xrs_clvm2_readangle, xrs_clvm2_readbyte, xrs_clvm2_readchar, xrs_clvm2_readcoord, xrs_clvm2_readfloat, xrs_clvm2_readlong, xrs_clvm2_readpicture, xrs_clvm2_readshort, xrs_clvm2_readstring};
pub use theme::{xrs_clvm2_initparticlespawner, xrs_clvm2_particletheme, xrs_clvm2_particlethemefree, xrs_clvm2_particlethemesave, xrs_clvm2_resetparticle, xrs_clvm2_spawnparticle, xrs_clvm2_spawnparticledelayed};
pub use traces::{xrs_clvm2_checkbottom, xrs_clvm2_checkpvs, xrs_clvm2_droptofloor, xrs_clvm2_getlight, xrs_clvm2_lightstyle, xrs_clvm2_pointcontents, xrs_clvm2_tracebox, xrs_clvm2_traceline, xrs_clvm2_tracetoss};
pub use view::{xrs_clvm2_adddynamiclight, xrs_clvm2_calcrefdef, xrs_clvm2_clearscene, xrs_clvm2_getmousepos, xrs_clvm2_project, xrs_clvm2_recalcview, xrs_clvm2_renderscene, xrs_clvm2_setlistener, xrs_clvm2_setview, xrs_clvm2_unproject};
pub use walk::xrs_clvm2_walkmove;
pub use vm::Env;
