// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Data shared with the C engine. Every struct here is mirrored in `engine/prvm_native.h`; the C side checks
//! sizes and offsets with static asserts, so a mismatch fails the build instead of corrupting memory.

use std::os::raw::c_char;

/// Bumped whenever the layout of anything in this file changes (also part of the cache key).
pub const ABI_VERSION: u32 = 1;

/// Byte offsets of the engine structures the generated code touches. Filled in by C with `offsetof`/`sizeof`,
/// so this crate never depends on the C struct definitions themselves.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub abi_version: u32,
    // prvm_prog_t
    pub prog_depth: i32,
    pub prog_stack: i32,
    pub prog_localstack: i32,
    pub prog_localstack_used: i32,
    pub prog_xfunction: i32,
    pub prog_xstatement: i32,
    pub prog_argc: i32,
    pub prog_functions: i32,
    pub prog_edicts: i32,
    pub prog_max_edicts: i32,
    pub prog_edictsfields: i32,
    pub prog_entityfieldsarea: i32,
    pub prog_allowworldwrites: i32,
    // prvm_stack_t
    pub stack_size: i32,
    pub stack_s: i32,
    pub stack_f: i32,
    // prvm_edict_t
    pub edict_size: i32,
    pub edict_fields: i32,
    // mfunction_t
    pub function_size: i32,
    // limits
    pub max_stack_depth: i32,
    pub localstack_size: i32,
}

impl Layout {
    pub fn as_bytes(&self) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&self.abi_version.to_le_bytes());
        for x in [
            self.prog_depth, self.prog_stack, self.prog_localstack, self.prog_localstack_used,
            self.prog_xfunction, self.prog_xstatement, self.prog_argc, self.prog_functions, self.prog_edicts,
            self.prog_max_edicts, self.prog_edictsfields, self.prog_entityfieldsarea, self.prog_allowworldwrites,
            self.stack_size, self.stack_s, self.stack_f, self.edict_size, self.edict_fields, self.function_size,
            self.max_stack_depth, self.localstack_size,
        ] {
            v.extend_from_slice(&x.to_le_bytes());
        }
        v
    }
}

/// `mstatement_t`: opcode and three operands (global indices or relative jumps).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Statement {
    pub op: i32,
    pub operand: [i32; 3],
}

/// The parts of `mfunction_t` the compiler needs (C copies them into this compact form).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct FuncDesc {
    pub first_statement: i32,
    pub parm_start: i32,
    pub locals: i32,
    pub numparms: i32,
    pub parm_size: [u8; 8],
}

/// Everything about one loaded progs that the compiler needs.
#[repr(C)]
pub struct Input {
    pub statements: *const Statement,
    pub numstatements: i32,
    pub funcs: *const FuncDesc,
    pub numfunctions: i32,
    pub numglobals: i32,
    pub entityfields: i32,
    /// Directory for the code cache, NUL terminated, or null for no cache.
    pub cache_dir: *const c_char,
    /// Max compiler threads, 0 = automatic.
    pub threads: i32,
}

/// Runtime context passed in the first argument register to every generated function (`xrs_qcctx_t` in C).
/// Field offsets are hard-coded into generated code through the `CTX_*` constants below.
#[repr(C)]
pub struct Ctx {
    pub prog: *mut u8,
    pub globals: *mut i32,
    pub natives: *const usize,
    pub jumpcount: i32,
    pub _pad: i32,
    pub h_error: usize,
    pub h_warn: usize,
    pub h_builtin: usize,
    pub h_strcmp: usize,
    pub h_nots: usize,
    pub h_gcstr: usize,
    pub h_state: usize,
    pub h_runaway: usize,
    pub gc_enable: *const i32,
}

pub const CTX_PROG: i32 = 0;
pub const CTX_GLOBALS: i32 = 8;
pub const CTX_NATIVES: i32 = 16;
pub const CTX_JUMPCOUNT: i32 = 24;
pub const CTX_H_ERROR: i32 = 32;
pub const CTX_H_WARN: i32 = 40;
pub const CTX_H_BUILTIN: i32 = 48;
pub const CTX_H_STRCMP: i32 = 56;
pub const CTX_H_NOTS: i32 = 64;
pub const CTX_H_GCSTR: i32 = 72;
pub const CTX_H_STATE: i32 = 80;
pub const CTX_H_RUNAWAY: i32 = 88;
pub const CTX_GC_ENABLE: i32 = 96;

const _: () = {
    assert!(std::mem::offset_of!(Ctx, prog) == CTX_PROG as usize);
    assert!(std::mem::offset_of!(Ctx, globals) == CTX_GLOBALS as usize);
    assert!(std::mem::offset_of!(Ctx, natives) == CTX_NATIVES as usize);
    assert!(std::mem::offset_of!(Ctx, jumpcount) == CTX_JUMPCOUNT as usize);
    assert!(std::mem::offset_of!(Ctx, h_error) == CTX_H_ERROR as usize);
    assert!(std::mem::offset_of!(Ctx, h_warn) == CTX_H_WARN as usize);
    assert!(std::mem::offset_of!(Ctx, h_builtin) == CTX_H_BUILTIN as usize);
    assert!(std::mem::offset_of!(Ctx, h_strcmp) == CTX_H_STRCMP as usize);
    assert!(std::mem::offset_of!(Ctx, h_nots) == CTX_H_NOTS as usize);
    assert!(std::mem::offset_of!(Ctx, h_gcstr) == CTX_H_GCSTR as usize);
    assert!(std::mem::offset_of!(Ctx, h_state) == CTX_H_STATE as usize);
    assert!(std::mem::offset_of!(Ctx, h_runaway) == CTX_H_RUNAWAY as usize);
    assert!(std::mem::offset_of!(Ctx, gc_enable) == CTX_GC_ENABLE as usize);
};

/// Error kinds for `h_error(ctx, kind, statement)`. C prints the interpreter's exact message for each.
/// `statement` = -1 means "leave prog->xstatement alone".
pub mod err {
    pub const NULLFUNC: i32 = 1;
    pub const CALLOUTSIDE: i32 = 2;
    pub const STACKOVERFLOW: i32 = 3;
    pub const LOCALSOVERFLOW: i32 = 4;
    pub const WRITE_OOB: i32 = 5;
    pub const ADDR_EDICT: i32 = 6;
    pub const ADDR_FIELD: i32 = 7;
    pub const READ_EDICT: i32 = 8;
    pub const READ_FIELD: i32 = 9;
    pub const GSTORE: i32 = 10;
    pub const GLOAD: i32 = 11;
    pub const BOUNDCHECK: i32 = 12;
    pub const LOADA: i32 = 13;
    pub const LOADP: i32 = 14;
}

/// Warning kinds for `h_warn(ctx, kind, statement, extra) -> prvm_gameplayfix_div0is0.integer`.
pub mod warn {
    pub const DIV_F: i32 = 1;
    pub const DIV_VF: i32 = 2;
    pub const DIV_I: i32 = 3;
    pub const DIV_IF: i32 = 4;
    pub const DIV_FI: i32 = 5;
    pub const DIV_U: i32 = 6;
    /// extra = field offset written in entity 0
    pub const WORLD: i32 = 7;
}
