// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Builtins that the server's, the client's and the menu's QuakeC programs share, and that do more than hand their
//! parameters on (the text part of the string builtins is `vmstr`).
//!
//! - `vm`: access to strings and edicts, and the engine's table `xrs_vmcmds_env`
//! - `find`: find, findfloat, findflags, their chained variants, nextent
//! - `tokens`: tokenize, tokenize_console
//! - `text`: strcat, strlen, cvar, cvar_string, cvar_defstring, cvar_description, and VM_VarString for the C
//! - `buffers`: strings in string buffers
//! - `files`: fgets
//! - `surface`: getsurface*
//!
//! The builtins have the C's signature and the tables of builtins point straight at them. Results, messages and their
//! order are the C's. Errors leave by longjmp, so nothing here holds anything to drop while it calls the engine.

mod buffers;
mod files;
mod find;
mod surface;
mod text;
mod tokens;
pub(crate) mod vm;

pub use buffers::{xrs_vm_buf_cvarlist, xrs_vm_buf_loadfile, xrs_vm_bufstr_add, xrs_vm_bufstr_free, xrs_vm_bufstr_get, xrs_vm_bufstr_set};
pub use files::xrs_vm_fgets;
pub use find::{xrs_vm_find, xrs_vm_findchain, xrs_vm_findchainflags, xrs_vm_findchainfloat, xrs_vm_findflags, xrs_vm_findfloat, xrs_vm_nextent};
pub use surface::{
    xrs_vm_getsurfaceclippedpoint, xrs_vm_getsurfacenearpoint, xrs_vm_getsurfacenormal, xrs_vm_getsurfacenumpoints, xrs_vm_getsurfacenumtriangles, xrs_vm_getsurfacepoint, xrs_vm_getsurfacepointattribute,
    xrs_vm_getsurfacetexture, xrs_vm_getsurfacetriangle,
};
pub use text::{xrs_vm_cvar, xrs_vm_cvar_defstring, xrs_vm_cvar_description, xrs_vm_cvar_string, xrs_vm_strcat, xrs_vm_strlen, xrs_vm_varstring};
pub use tokens::{xrs_vm_tokenize, xrs_vm_tokenize_console};
