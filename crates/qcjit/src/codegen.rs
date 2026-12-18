// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Andreas Kirsch (BlackHC)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_exec.c and prvm_execprogram.h (the QuakeC interpreter, which this compiles to machine code with the same semantics) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Translates one QuakeC function to Cranelift IR and machine code.
//!
//! The rule for every opcode: do exactly what `engine/prvm_execprogram.h` does, in the same order of loads and
//! stores, because operands may alias (a statement may write a global that it reads afterwards). Values are
//! never kept in registers across a store, and float maths is plain IEEE single precision: Cranelift never
//! fuses or reorders floating point operations, so results are bit-identical to the C interpreter.
//!
//! Function entry and exit maintain the interpreter's call stack (`prog->stack`, `depth`, `xfunction`,
//! `xstatement`) and locals stack exactly, so builtins, error reports and the interpreter itself see the same
//! state. Only the profiling counters (`prvm_profile`, coverage) are not updated; the C side switches back to
//! the interpreter whenever one of those debugging features is enabled.
//!
//! The generated code has no relocations: everything external (the prog, globals, helpers, other functions)
//! is reached through the context pointer in the first argument. That is what makes it cacheable on disk.

use crate::abi::{err, warn, FuncDesc, Layout, Statement};
use crate::abi::{
    CTX_GC_ENABLE, CTX_GLOBALS, CTX_H_BUILTIN, CTX_H_ERROR, CTX_H_GCSTR, CTX_H_NOTS, CTX_H_RUNAWAY, CTX_H_STATE,
    CTX_H_STRCMP, CTX_H_WARN, CTX_JUMPCOUNT, CTX_NATIVES, CTX_PROG,
};
use crate::ops as op;
use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F32, I32, I64, I8};
use cranelift_codegen::ir::{AbiParam, Block, Function, InstBuilder, MemFlagsData, SigRef, Signature, TrapCode, UserFuncName, Value};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use std::collections::{BTreeMap, BTreeSet};

/// Read-only view of a loaded progs.
pub struct Prog<'a> {
    pub statements: &'a [Statement],
    pub funcs: &'a [FuncDesc],
    pub numglobals: i32,
    pub entityfields: i32,
    pub layout: Layout,
}

/// Machine code of one function. Must be placed in executable memory as is (no relocations).
pub struct Code {
    pub bytes: Vec<u8>,
}

/// Statements reachable from the entry of a function, and which of them start a basic block.
fn reachable(p: &Prog, first: i32) -> Result<(BTreeSet<i32>, BTreeSet<i32>), String> {
    let n = p.statements.len() as i32;
    let mut seen = BTreeSet::new();
    let mut leaders = BTreeSet::new();
    let mut work = vec![first];
    leaders.insert(first);
    let check = |s: i32| if s < 0 || s >= n { Err(format!("statement {s} out of range")) } else { Ok(s) };
    while let Some(s) = work.pop() {
        check(s)?;
        if !seen.insert(s) {
            continue;
        }
        let st = p.statements[s as usize];
        let mut push = |t: i32, leader: bool, work: &mut Vec<i32>| -> Result<(), String> {
            check(t)?;
            if leader {
                leaders.insert(t);
            }
            work.push(t);
            Ok(())
        };
        match st.op {
            op::RETURN | op::DONE => {}
            op::GOTO => push(s + st.operand[0], true, &mut work)?,
            op::IF | op::IFNOT => {
                push(s + st.operand[1], true, &mut work)?;
                push(s + 1, true, &mut work)?;
            }
            _ => push(s + 1, false, &mut work)?,
        }
    }
    Ok((seen, leaders))
}

struct Sigs {
    native: SigRef,
    error: SigRef,
    warn: SigRef,
    i32_void: SigRef,
    i32_ret: SigRef,
    i32i32_ret: SigRef,
}

fn sig(params: &[cranelift_codegen::ir::Type], ret: Option<cranelift_codegen::ir::Type>) -> Signature {
    let mut s = Signature::new(CallConv::SystemV);
    s.params.push(AbiParam::new(I64)); // ctx
    for &t in params {
        s.params.push(AbiParam::new(t));
    }
    if let Some(r) = ret {
        s.returns.push(AbiParam::new(r));
    }
    s
}

pub fn native_signature() -> Signature {
    sig(&[], None)
}

struct Gen<'a, 'b> {
    b: FunctionBuilder<'b>,
    p: &'a Prog<'a>,
    l: Layout,
    ctx: Value,
    prog: Value,
    globals: Value,
    natives: Value,
    sigs: Sigs,
    blocks: BTreeMap<i32, Block>,
    /// one shared cold block per error kind, taking the statement number as parameter (keeps code small)
    err_blocks: BTreeMap<i32, Block>,
}

const MF: MemFlagsData = MemFlagsData::trusted();

impl<'a, 'b> Gen<'a, 'b> {
    // ---- small helpers ---------------------------------------------------------------------------------
    fn ic32(&mut self, v: u32) -> Value {
        self.b.ins().iconst(I32, v as i64)
    }
    fn ldi(&mut self, g: i32) -> Value {
        self.b.ins().load(I32, MF, self.globals, g.wrapping_mul(4))
    }
    fn ldf(&mut self, g: i32) -> Value {
        self.b.ins().load(F32, MF, self.globals, g.wrapping_mul(4))
    }
    fn st(&mut self, g: i32, v: Value) {
        self.b.ins().store(MF, v, self.globals, g.wrapping_mul(4));
    }
    fn prog_i32(&mut self, off: i32) -> Value {
        self.b.ins().load(I32, MF, self.prog, off)
    }
    fn prog_ptr(&mut self, off: i32) -> Value {
        self.b.ins().load(I64, MF, self.prog, off)
    }
    fn helper(&mut self, off: i32) -> Value {
        self.b.ins().load(I64, MF, self.ctx, off)
    }
    /// i32 index -> byte offset added to a pointer (`base + uext(idx) * scale`)
    fn index_u(&mut self, base: Value, idx: Value, scale: i64) -> Value {
        let w = self.b.ins().uextend(I64, idx);
        let o = self.b.ins().imul_imm_s(w, scale);
        self.b.ins().iadd(base, o)
    }
    fn index_s(&mut self, base: Value, idx: Value, scale: i64) -> Value {
        let w = self.b.ins().sextend(I64, idx);
        let o = self.b.ins().imul_imm_s(w, scale);
        self.b.ins().iadd(base, o)
    }
    fn b2f(&mut self, c: Value) -> Value {
        let one = self.b.ins().f32const(1.0f32);
        let zero = self.b.ins().f32const(0.0f32);
        self.b.ins().select(c, one, zero)
    }
    fn b2i(&mut self, c: Value) -> Value {
        self.b.ins().uextend(I32, c)
    }
    /// FLOAT_IS_TRUE_FOR_INT: anything but +0 and -0 bit patterns
    fn truth(&mut self, v: Value) -> Value {
        let m = self.b.ins().band_imm_s(v, 0x7fff_ffff);
        self.b.ins().icmp_imm_s(IntCC::NotEqual, m, 0)
    }
    /// C `(int)float` on x86-64 (cvttss2si): truncate, INT_MIN for NaN and out of range values.
    fn ftoi(&mut self, v: Value) -> Value {
        let lo = self.b.ins().f32const(-2147483648.0f32);
        let hi = self.b.ins().f32const(2147483648.0f32);
        let ge = self.b.ins().fcmp(FloatCC::GreaterThanOrEqual, v, lo);
        let lt = self.b.ins().fcmp(FloatCC::LessThan, v, hi);
        let ok = self.b.ins().band(ge, lt);
        let sat = self.b.ins().fcvt_to_sint_sat(I32, v);
        let min = self.ic32(0x8000_0000);
        self.b.ins().select(ok, sat, min)
    }
    fn itof(&mut self, v: Value) -> Value {
        self.b.ins().fcvt_from_sint(F32, v)
    }
    fn fzero(&mut self) -> Value {
        self.b.ins().f32const(0.0f32)
    }

    /// The shared error exit for `kind` (filled in by `emit_error_blocks`).
    fn err_block(&mut self, kind: i32) -> Block {
        if let Some(&b) = self.err_blocks.get(&kind) {
            return b;
        }
        let b = self.b.create_block();
        self.b.append_block_param(b, I32);
        self.b.set_cold_block(b);
        self.err_blocks.insert(kind, b);
        b
    }
    /// Calls the (noreturn) error helper if `cond` is true, otherwise continues in a fresh block.
    fn error_if(&mut self, cond: Value, kind: i32, s: i32) {
        let bad = self.err_block(kind);
        let ok = self.b.create_block();
        let sv = self.b.ins().iconst(I32, s as u32 as i64);
        self.b.ins().brif(cond, bad, &[sv.into()], ok, &[]);
        self.b.switch_to_block(ok);
        self.b.seal_block(ok);
    }
    /// Unconditional error (ends the current block).
    fn call_error(&mut self, kind: i32, s: i32) {
        let bad = self.err_block(kind);
        let sv = self.b.ins().iconst(I32, s as u32 as i64);
        self.b.ins().jump(bad, &[sv.into()]);
    }
    fn emit_error_blocks(&mut self) {
        let blocks: Vec<(i32, Block)> = self.err_blocks.iter().map(|(&k, &b)| (k, b)).collect();
        for (kind, blk) in blocks {
            self.b.switch_to_block(blk);
            let sv = self.b.block_params(blk)[0];
            let f = self.helper(CTX_H_ERROR);
            let k = self.b.ins().iconst(I32, kind as i64);
            let ctx = self.ctx;
            self.b.ins().call_indirect(self.sigs.error, f, &[ctx, k, sv]);
            self.b.ins().trap(TrapCode::unwrap_user(1));
        }
    }
    fn call_warn(&mut self, kind: i32, s: i32, extra: Value) -> Value {
        let f = self.helper(CTX_H_WARN);
        let k = self.b.ins().iconst(I32, kind as i64);
        let sv = self.b.ins().iconst(I32, s as i64);
        let ctx = self.ctx;
        let c = self.b.ins().call_indirect(self.sigs.warn, f, &[ctx, k, sv, extra]);
        self.b.inst_results(c)[0]
    }
    /// The interpreter's "refresh the garbage collection on the string" when prvm_garbagecollection_enable.
    fn gc_refresh(&mut self, v: Value) {
        let p = self.helper(CTX_GC_ENABLE);
        let en = self.b.ins().load(I32, MF, p, 0);
        let call = self.b.create_block();
        let next = self.b.create_block();
        self.b.ins().brif(en, call, &[], next, &[]);
        self.b.switch_to_block(call);
        self.b.seal_block(call);
        let f = self.helper(CTX_H_GCSTR);
        let ctx = self.ctx;
        self.b.ins().call_indirect(self.sigs.i32_void, f, &[ctx, v]);
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(next);
        self.b.seal_block(next);
    }

    /// Copies `n` 32-bit words from `src+soff` to `dst+doff` in ascending order.
    fn copy_words(&mut self, dst: Value, doff: i32, src: Value, soff: i32, n: i32) {
        if n <= 8 {
            for i in 0..n {
                let v = self.b.ins().load(I32, MF, src, soff + i * 4);
                self.b.ins().store(MF, v, dst, doff + i * 4);
            }
            return;
        }
        let head = self.b.create_block();
        let body = self.b.create_block();
        let done = self.b.create_block();
        self.b.append_block_param(head, I64);
        let zero = self.b.ins().iconst(I64, 0);
        self.b.ins().jump(head, &[zero.into()]);
        self.b.switch_to_block(head);
        let i = self.b.block_params(head)[0];
        let end = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, i, n as i64);
        self.b.ins().brif(end, done, &[], body, &[]);
        self.b.switch_to_block(body);
        self.b.seal_block(body);
        let o = self.b.ins().imul_imm_s(i, 4);
        let s = self.b.ins().iadd(src, o);
        let d = self.b.ins().iadd(dst, o);
        let v = self.b.ins().load(I32, MF, s, soff);
        self.b.ins().store(MF, v, d, doff);
        let i1 = self.b.ins().iadd_imm_s(i, 1);
        self.b.ins().jump(head, &[i1.into()]);
        self.b.seal_block(head);
        self.b.switch_to_block(done);
        self.b.seal_block(done);
    }

    // ---- function entry / exit (PRVM_EnterFunction / PRVM_LeaveFunction) ---------------------------------
    fn prologue(&mut self, fi: usize, f: &FuncDesc) {
        let l = self.l;
        let depth = self.prog_i32(l.prog_depth);
        let base = self.b.ins().iadd_imm_s(self.prog, l.prog_stack as i64);
        let ent = self.index_s(base, depth, l.stack_size as i64);
        let xs = self.prog_i32(l.prog_xstatement);
        self.b.ins().store(MF, xs, ent, l.stack_s);
        let xf = self.prog_ptr(l.prog_xfunction);
        self.b.ins().store(MF, xf, ent, l.stack_f);
        let d1 = self.b.ins().iadd_imm_s(depth, 1);
        self.b.ins().store(MF, d1, self.prog, l.prog_depth);
        let over = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, d1, l.max_stack_depth as i64);
        self.error_if(over, err::STACKOVERFLOW, -1);

        let c = f.locals;
        if c > 0 {
            let used = self.prog_i32(l.prog_localstack_used);
            let need = self.b.ins().iadd_imm_s(used, c as i64);
            let over = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, need, l.localstack_size as i64);
            self.error_if(over, err::LOCALSOVERFLOW, -1);
            let ls = self.b.ins().iadd_imm_s(self.prog, l.prog_localstack as i64);
            let dst = self.index_s(ls, used, 4);
            let g = self.globals;
            self.copy_words(dst, 0, g, f.parm_start * 4, c);
            self.b.ins().store(MF, need, self.prog, l.prog_localstack_used);
        }
        // copy parameters
        let mut o = f.parm_start;
        for i in 0..f.numparms.clamp(0, 8) {
            for j in 0..f.parm_size[i as usize] as i32 {
                let v = self.ldi(op::OFS_PARM0 + i * 3 + j);
                self.st(o, v);
                o += 1;
            }
        }
        let funcs = self.prog_ptr(l.prog_functions);
        let me = self.b.ins().iadd_imm_s(funcs, fi as i64 * l.function_size as i64);
        self.b.ins().store(MF, me, self.prog, l.prog_xfunction);
    }

    fn epilogue(&mut self, f: &FuncDesc, s: i32, a: i32) {
        let l = self.l;
        for i in 0..3 {
            let v = self.ldi(a + i);
            self.st(op::OFS_RETURN + i, v);
        }
        let sv = self.b.ins().iconst(I32, s as i64);
        self.b.ins().store(MF, sv, self.prog, l.prog_xstatement);
        let c = f.locals;
        if c > 0 {
            let used = self.prog_i32(l.prog_localstack_used);
            let u2 = self.b.ins().iadd_imm_s(used, -(c as i64));
            self.b.ins().store(MF, u2, self.prog, l.prog_localstack_used);
            let ls = self.b.ins().iadd_imm_s(self.prog, l.prog_localstack as i64);
            let src = self.index_s(ls, u2, 4);
            let g = self.globals;
            self.copy_words(g, f.parm_start * 4, src, 0, c);
        }
        let depth = self.prog_i32(l.prog_depth);
        let d = self.b.ins().iadd_imm_s(depth, -1);
        self.b.ins().store(MF, d, self.prog, l.prog_depth);
        let base = self.b.ins().iadd_imm_s(self.prog, l.prog_stack as i64);
        let ent = self.index_s(base, d, l.stack_size as i64);
        let xf = self.b.ins().load(I64, MF, ent, l.stack_f);
        self.b.ins().store(MF, xf, self.prog, l.prog_xfunction);
        self.b.ins().return_(&[]);
    }

    // ---- control flow -------------------------------------------------------------------------------------
    /// Taken jump: count it like the interpreter (runaway loop check), then go to `target`.
    fn jump_counted(&mut self, target: i32) {
        let jc = self.b.ins().load(I32, MF, self.ctx, CTX_JUMPCOUNT);
        let jc1 = self.b.ins().iadd_imm_s(jc, 1);
        self.b.ins().store(MF, jc1, self.ctx, CTX_JUMPCOUNT);
        let hit = self.b.ins().icmp_imm_s(IntCC::Equal, jc1, op::RUNAWAY_JUMPS as i64);
        let cold = self.b.create_block();
        self.b.set_cold_block(cold);
        let tb = self.blocks[&target];
        self.b.ins().brif(hit, cold, &[], tb, &[]);
        self.b.switch_to_block(cold);
        self.b.seal_block(cold);
        let f = self.helper(CTX_H_RUNAWAY);
        let sv = self.b.ins().iconst(I32, (target - 1) as i64);
        let ctx = self.ctx;
        self.b.ins().call_indirect(self.sigs.i32_void, f, &[ctx, sv]);
        self.b.ins().jump(tb, &[]);
    }

    fn call(&mut self, s: i32, n: i32, a: i32) {
        let l = self.l;
        let sv = self.b.ins().iconst(I32, s as i64);
        self.b.ins().store(MF, sv, self.prog, l.prog_xstatement);
        let nv = self.b.ins().iconst(I32, n as i64);
        self.b.ins().store(MF, nv, self.prog, l.prog_argc);
        let fnum = self.ldi(a);
        let isnull = self.b.ins().icmp_imm_s(IntCC::Equal, fnum, 0);
        self.error_if(isnull, err::NULLFUNC, s);
        let out = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, fnum, self.p.funcs.len() as i64);
        self.error_if(out, err::CALLOUTSIDE, s);
        let np = self.index_u(self.natives, fnum, 8);
        let target = self.b.ins().load(I64, MF, np, 0);
        let native = self.b.create_block();
        let builtin = self.b.create_block();
        let next = self.b.create_block();
        self.b.ins().brif(target, native, &[], builtin, &[]);
        self.b.switch_to_block(native);
        self.b.seal_block(native);
        let ctx = self.ctx;
        self.b.ins().call_indirect(self.sigs.native, target, &[ctx]);
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(builtin);
        self.b.seal_block(builtin);
        let h = self.helper(CTX_H_BUILTIN);
        self.b.ins().call_indirect(self.sigs.i32_void, h, &[ctx, fnum]);
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(next);
        self.b.seal_block(next);
    }

    // ---- pointer opcodes -------------------------------------------------------------------------------------
    /// STOREP_*: resolve `addr` like the interpreter (entity >= 1, then globals >= 1, then world with warning).
    /// `w` is 1 for scalars, 3 for vectors.
    fn storep_ptr(&mut self, s: i32, addr: Value, w: u32) -> Value {
        let l = self.l;
        let ng = self.p.numglobals as u32;
        let ef = self.p.entityfields as u32;
        let e0 = op::GLOBALSBASE.wrapping_add(ng);
        let e1 = e0.wrapping_add(ef);
        let extra = if w == 3 { 2 } else { 0 };
        let done = self.b.create_block();
        self.b.append_block_param(done, I64);

        // entity >= 1
        let area = self.prog_i32(l.prog_entityfieldsarea);
        let lim = self.b.ins().iadd_imm_s(area, -((ef + extra) as i64));
        let e1v = self.ic32(e1);
        let o = self.b.ins().isub(addr, e1v);
        let inent = self.b.ins().icmp(IntCC::UnsignedLessThan, o, lim);
        let ent = self.b.create_block();
        let g = self.b.create_block();
        self.b.ins().brif(inent, ent, &[], g, &[]);
        self.b.switch_to_block(ent);
        self.b.seal_block(ent);
        let ef_ptr = self.prog_ptr(l.prog_edictsfields);
        let p0 = self.index_u(ef_ptr, o, 4);
        let p = self.b.ins().iadd_imm_s(p0, ef as i64 * 4);
        self.b.ins().jump(done, &[p.into()]);

        // global >= 1
        self.b.switch_to_block(g);
        self.b.seal_block(g);
        let g1 = self.ic32(op::GLOBALSBASE.wrapping_add(1));
        let o2 = self.b.ins().isub(addr, g1);
        let glim = if w == 3 { ng.wrapping_sub(3) } else { ng.wrapping_sub(1) };
        let ing = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, o2, glim as i32 as i64);
        let gb = self.b.create_block();
        let wb = self.b.create_block();
        self.b.ins().brif(ing, gb, &[], wb, &[]);
        self.b.switch_to_block(gb);
        self.b.seal_block(gb);
        let p = self.index_u(self.globals, o2, 4);
        let p = self.b.ins().iadd_imm_s(p, 4);
        self.b.ins().jump(done, &[p.into()]);

        // world (entity 0)
        self.b.switch_to_block(wb);
        self.b.seal_block(wb);
        let e0v = self.ic32(e0);
        let o3 = self.b.ins().isub(addr, e0v);
        let wlim = if w == 3 { ef.wrapping_sub(2) } else { ef };
        let inw = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, o3, wlim as i32 as i64);
        let world = self.b.create_block();
        let bad = self.b.create_block();
        self.b.set_cold_block(world);
        self.b.set_cold_block(bad);
        self.b.ins().brif(inw, world, &[], bad, &[]);
        self.b.switch_to_block(bad);
        self.b.seal_block(bad);
        self.call_error(err::WRITE_OOB, s);
        self.b.switch_to_block(world);
        self.b.seal_block(world);
        let allow = self.b.ins().load(I8, MF, self.prog, l.prog_allowworldwrites);
        let warnb = self.b.create_block();
        let wdone = self.b.create_block();
        self.b.ins().brif(allow, wdone, &[], warnb, &[]);
        self.b.switch_to_block(warnb);
        self.b.seal_block(warnb);
        self.call_warn(warn::WORLD, s, o3);
        self.b.ins().jump(wdone, &[]);
        self.b.switch_to_block(wdone);
        self.b.seal_block(wdone);
        let ef_ptr = self.prog_ptr(l.prog_edictsfields);
        let p = self.index_u(ef_ptr, o3, 4);
        self.b.ins().jump(done, &[p.into()]);

        self.b.switch_to_block(done);
        self.b.seal_block(done);
        self.b.block_params(done)[0]
    }

    /// LOADP_*: entity area (including world), then globals from 0.
    fn loadp_ptr(&mut self, s: i32, addr: Value, w: u32) -> Value {
        let l = self.l;
        let ng = self.p.numglobals as u32;
        let e0 = op::GLOBALSBASE.wrapping_add(ng);
        let done = self.b.create_block();
        self.b.append_block_param(done, I64);
        let area = self.prog_i32(l.prog_entityfieldsarea);
        let lim = if w == 3 { self.b.ins().iadd_imm_s(area, -2) } else { area };
        let e0v = self.ic32(e0);
        let o = self.b.ins().isub(addr, e0v);
        let inent = self.b.ins().icmp(IntCC::UnsignedLessThan, o, lim);
        let ent = self.b.create_block();
        let g = self.b.create_block();
        self.b.ins().brif(inent, ent, &[], g, &[]);
        self.b.switch_to_block(ent);
        self.b.seal_block(ent);
        let ef_ptr = self.prog_ptr(l.prog_edictsfields);
        let p = self.index_u(ef_ptr, o, 4);
        self.b.ins().jump(done, &[p.into()]);
        self.b.switch_to_block(g);
        self.b.seal_block(g);
        let gb = self.ic32(op::GLOBALSBASE);
        let o2 = self.b.ins().isub(addr, gb);
        let glim = if w == 3 { ng.wrapping_sub(2) } else { ng };
        let ing = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, o2, glim as i32 as i64);
        let notg = self.b.ins().bxor_imm_s(ing, 1);
        self.error_if(notg, err::LOADP, s);
        let p = self.index_u(self.globals, o2, 4);
        self.b.ins().jump(done, &[p.into()]);
        self.b.switch_to_block(done);
        self.b.seal_block(done);
        self.b.block_params(done)[0]
    }

    /// LOAD_* / ADDRESS bounds checks: edict number, then field offset.
    fn check_edict_field(&mut self, s: i32, e: Value, f: Value, flim: u32, ekind: i32, fkind: i32) {
        let max = self.prog_i32(self.l.prog_max_edicts);
        let bad = self.b.ins().icmp(IntCC::UnsignedGreaterThanOrEqual, e, max);
        self.error_if(bad, ekind, s);
        let bad = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, f, flim as i32 as i64);
        self.error_if(bad, fkind, s);
    }
    /// `ed->fields.ip + f` for edict number `e`
    fn field_ptr(&mut self, e: Value, f: Value, signed: bool) -> Value {
        let edicts = self.prog_ptr(self.l.prog_edicts);
        let ed = if signed { self.index_s(edicts, e, self.l.edict_size as i64) } else { self.index_u(edicts, e, self.l.edict_size as i64) };
        let fields = self.b.ins().load(I64, MF, ed, self.l.edict_fields);
        self.index_s(fields, f, 4)
    }

    /// Division by zero handling shared by DIV_F, DIV_VF, DIV_IF, DIV_FI: `is_zero` -> warning, then either
    /// store zeros (prvm_gameplayfix_div0is0) or divide anyway like the interpreter.
    fn div_guard(&mut self, s: i32, is_zero: Value, kind: i32, c: i32, width: i32) -> Block {
        let warnb = self.b.create_block();
        let divb = self.b.create_block();
        let next = self.b.create_block();
        self.b.set_cold_block(warnb);
        self.b.ins().brif(is_zero, warnb, &[], divb, &[]);
        self.b.switch_to_block(warnb);
        self.b.seal_block(warnb);
        let z = self.b.ins().iconst(I32, 0);
        let flag = self.call_warn(kind, s, z);
        let zb = self.b.create_block();
        self.b.ins().brif(flag, zb, &[], divb, &[]);
        self.b.switch_to_block(zb);
        self.b.seal_block(zb);
        let f0 = self.fzero();
        for i in 0..width {
            self.st(c + i, f0);
        }
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(divb);
        self.b.seal_block(divb);
        next
    }

    // ---- one statement ---------------------------------------------------------------------------------------
    /// Returns true if the statement ended the block (jump/return).
    fn stmt(&mut self, f: &FuncDesc, s: i32, stmt: Statement) -> Result<bool, String> {
        let [a, b, c] = stmt.operand;
        let opc = stmt.op;
        use op::*;
        macro_rules! fbin {
            ($m:ident) => {{
                let x = self.ldf(a);
                let y = self.ldf(b);
                let r = self.b.ins().$m(x, y);
                self.st(c, r);
            }};
        }
        macro_rules! vbin {
            ($m:ident) => {{
                for i in 0..3 {
                    let x = self.ldf(a + i);
                    let y = self.ldf(b + i);
                    let r = self.b.ins().$m(x, y);
                    self.st(c + i, r);
                }
            }};
        }
        macro_rules! fcmp_f {
            ($cc:expr) => {{
                let x = self.ldf(a);
                let y = self.ldf(b);
                let r = self.b.ins().fcmp($cc, x, y);
                let r = self.b2f(r);
                self.st(c, r);
            }};
        }
        macro_rules! icmp_to {
            ($cc:expr, $conv:ident) => {{
                let x = self.ldi(a);
                let y = self.ldi(b);
                let r = self.b.ins().icmp($cc, x, y);
                let r = self.$conv(r);
                self.st(c, r);
            }};
        }
        macro_rules! ibin {
            ($m:ident) => {{
                let x = self.ldi(a);
                let y = self.ldi(b);
                let r = self.b.ins().$m(x, y);
                self.st(c, r);
            }};
        }
        // int op float -> float, float op int -> float
        macro_rules! if_f {
            ($m:ident) => {{
                let x = self.ldi(a);
                let x = self.itof(x);
                let y = self.ldf(b);
                let r = self.b.ins().$m(x, y);
                self.st(c, r);
            }};
        }
        macro_rules! fi_f {
            ($m:ident) => {{
                let x = self.ldf(a);
                let y = self.ldi(b);
                let y = self.itof(y);
                let r = self.b.ins().$m(x, y);
                self.st(c, r);
            }};
        }
        macro_rules! if_cmp {
            ($cc:expr) => {{
                let x = self.ldi(a);
                let x = self.itof(x);
                let y = self.ldf(b);
                let r = self.b.ins().fcmp($cc, x, y);
                let r = self.b2i(r);
                self.st(c, r);
            }};
        }
        macro_rules! fi_cmp {
            ($cc:expr) => {{
                let x = self.ldf(a);
                let y = self.ldi(b);
                let y = self.itof(y);
                let r = self.b.ins().fcmp($cc, x, y);
                let r = self.b2i(r);
                self.st(c, r);
            }};
        }

        match opc {
            ADD_F => fbin!(fadd),
            SUB_F => fbin!(fsub),
            MUL_F => fbin!(fmul),
            ADD_V => vbin!(fadd),
            SUB_V => vbin!(fsub),
            MUL_V => {
                let (a0, b0, a1, b1, a2, b2) = (self.ldf(a), self.ldf(b), self.ldf(a + 1), self.ldf(b + 1), self.ldf(a + 2), self.ldf(b + 2));
                let m0 = self.b.ins().fmul(a0, b0);
                let m1 = self.b.ins().fmul(a1, b1);
                let s01 = self.b.ins().fadd(m0, m1);
                let m2 = self.b.ins().fmul(a2, b2);
                let r = self.b.ins().fadd(s01, m2);
                self.st(c, r);
            }
            MUL_FV => {
                let t = self.ldf(a);
                for i in 0..3 {
                    let y = self.ldf(b + i);
                    let r = self.b.ins().fmul(t, y);
                    self.st(c + i, r);
                }
            }
            MUL_VF => {
                let t = self.ldf(b);
                for i in 0..3 {
                    let x = self.ldf(a + i);
                    let r = self.b.ins().fmul(t, x);
                    self.st(c + i, r);
                }
            }
            MUL_VI => {
                for i in 0..3 {
                    let y = self.ldi(b);
                    let y = self.itof(y);
                    let x = self.ldf(a + i);
                    let r = self.b.ins().fmul(y, x);
                    self.st(c + i, r);
                }
            }
            DIV_F => {
                let y = self.ldf(b);
                let z = self.fzero();
                let is0 = self.b.ins().fcmp(FloatCC::Equal, y, z);
                let next = self.div_guard(s, is0, warn::DIV_F, c, 1);
                fbin!(fdiv);
                self.b.ins().jump(next, &[]);
                self.b.switch_to_block(next);
                self.b.seal_block(next);
            }
            DIV_VF => {
                let y = self.ldf(b);
                let z = self.fzero();
                let is0 = self.b.ins().fcmp(FloatCC::Equal, y, z);
                let next = self.div_guard(s, is0, warn::DIV_VF, c, 3);
                let t = self.ldf(b);
                for i in 0..3 {
                    let x = self.ldf(a + i);
                    let r = self.b.ins().fdiv(x, t);
                    self.st(c + i, r);
                }
                self.b.ins().jump(next, &[]);
                self.b.switch_to_block(next);
                self.b.seal_block(next);
            }
            DIV_IF => {
                let y = self.ldf(b);
                let z = self.fzero();
                let is0 = self.b.ins().fcmp(FloatCC::Equal, y, z);
                let next = self.div_guard(s, is0, warn::DIV_IF, c, 1);
                if_f!(fdiv);
                self.b.ins().jump(next, &[]);
                self.b.switch_to_block(next);
                self.b.seal_block(next);
            }
            DIV_FI => {
                let y = self.ldi(b);
                let is0 = self.b.ins().icmp_imm_s(IntCC::Equal, y, 0);
                let next = self.div_guard(s, is0, warn::DIV_FI, c, 1);
                fi_f!(fdiv);
                self.b.ins().jump(next, &[]);
                self.b.switch_to_block(next);
                self.b.seal_block(next);
            }
            DIV_I | DIV_U => {
                let x = self.ldi(a);
                let y = self.ldi(b);
                let nz = self.b.ins().icmp_imm_s(IntCC::NotEqual, y, 0);
                let ok = if opc == DIV_I {
                    let m1 = self.b.ins().icmp_imm_s(IntCC::Equal, y, -1i64);
                    let mn = self.b.ins().icmp_imm_s(IntCC::Equal, x, i32::MIN as i64);
                    let ovf = self.b.ins().band(m1, mn);
                    let nov = self.b.ins().bxor_imm_s(ovf, 1);
                    self.b.ins().band(nz, nov)
                } else {
                    nz
                };
                let divb = self.b.create_block();
                let warnb = self.b.create_block();
                let next = self.b.create_block();
                self.b.set_cold_block(warnb);
                self.b.ins().brif(ok, divb, &[], warnb, &[]);
                self.b.switch_to_block(divb);
                self.b.seal_block(divb);
                let r = if opc == DIV_I { self.b.ins().sdiv(x, y) } else { self.b.ins().udiv(x, y) };
                self.st(c, r);
                self.b.ins().jump(next, &[]);
                self.b.switch_to_block(warnb);
                self.b.seal_block(warnb);
                let z = self.b.ins().iconst(I32, 0);
                self.call_warn(if opc == DIV_I { warn::DIV_I } else { warn::DIV_U }, s, z);
                self.st(c, z);
                self.b.ins().jump(next, &[]);
                self.b.switch_to_block(next);
                self.b.seal_block(next);
            }
            BITAND_F | BITOR_F => {
                let x = self.ldf(a);
                let x = self.ftoi(x);
                let y = self.ldf(b);
                let y = self.ftoi(y);
                let r = if opc == BITAND_F { self.b.ins().band(x, y) } else { self.b.ins().bor(x, y) };
                let r = self.itof(r);
                self.st(c, r);
            }
            GE_F => fcmp_f!(FloatCC::GreaterThanOrEqual),
            LE_F => fcmp_f!(FloatCC::LessThanOrEqual),
            GT_F => fcmp_f!(FloatCC::GreaterThan),
            LT_F => fcmp_f!(FloatCC::LessThan),
            EQ_F => fcmp_f!(FloatCC::Equal),
            NE_F => fcmp_f!(FloatCC::NotEqual),
            AND_F | OR_F => {
                let x = self.ldi(a);
                let x = self.truth(x);
                let y = self.ldi(b);
                let y = self.truth(y);
                let r = if opc == AND_F { self.b.ins().band(x, y) } else { self.b.ins().bor(x, y) };
                let r = self.b2f(r);
                self.st(c, r);
            }
            NOT_F => {
                let x = self.ldi(a);
                let m = self.b.ins().band_imm_s(x, 0x7fff_ffff);
                let r = self.b.ins().icmp_imm_s(IntCC::Equal, m, 0);
                let r = self.b2f(r);
                self.st(c, r);
            }
            NOT_V => {
                let z = self.fzero();
                let mut acc = None;
                for i in 0..3 {
                    let x = self.ldf(a + i);
                    let e = self.b.ins().fcmp(FloatCC::Equal, x, z);
                    acc = Some(match acc {
                        None => e,
                        Some(p) => self.b.ins().band(p, e),
                    });
                }
                let r = self.b2f(acc.unwrap());
                self.st(c, r);
            }
            NOT_S => {
                let x = self.ldi(a);
                let h = self.helper(CTX_H_NOTS);
                let ctx = self.ctx;
                let call = self.b.ins().call_indirect(self.sigs.i32_ret, h, &[ctx, x]);
                let r = self.b.inst_results(call)[0];
                let r = self.itof(r);
                self.st(c, r);
            }
            NOT_FNC | NOT_ENT => {
                let x = self.ldi(a);
                let r = self.b.ins().icmp_imm_s(IntCC::Equal, x, 0);
                let r = self.b2f(r);
                self.st(c, r);
            }
            EQ_V | NE_V => {
                let mut acc = None;
                for i in 0..3 {
                    let x = self.ldf(a + i);
                    let y = self.ldf(b + i);
                    let e = self.b.ins().fcmp(if opc == EQ_V { FloatCC::Equal } else { FloatCC::NotEqual }, x, y);
                    acc = Some(match acc {
                        None => e,
                        Some(p) if opc == EQ_V => self.b.ins().band(p, e),
                        Some(p) => self.b.ins().bor(p, e),
                    });
                }
                let r = self.b2f(acc.unwrap());
                self.st(c, r);
            }
            EQ_S | NE_S => {
                let x = self.ldi(a);
                let y = self.ldi(b);
                let h = self.helper(CTX_H_STRCMP);
                let ctx = self.ctx;
                let call = self.b.ins().call_indirect(self.sigs.i32i32_ret, h, &[ctx, x, y]);
                let r = self.b.inst_results(call)[0];
                let r = if opc == EQ_S {
                    let e = self.b.ins().icmp_imm_s(IntCC::Equal, r, 0);
                    self.b2f(e)
                } else {
                    self.itof(r) // the interpreter stores strcmp()'s raw result as a float
                };
                self.st(c, r);
            }
            EQ_E | EQ_FNC => icmp_to!(IntCC::Equal, b2f),
            NE_E | NE_FNC => icmp_to!(IntCC::NotEqual, b2f),

            STORE_F | STORE_ENT | STORE_FLD | STORE_FNC | STORE_I | STORE_P => {
                let x = self.ldi(a);
                self.st(b, x);
            }
            STORE_S => {
                let x = self.ldi(a);
                self.gc_refresh(x);
                let x = self.ldi(a);
                self.st(b, x);
            }
            STORE_V => {
                for i in 0..3 {
                    let x = self.ldi(a + i);
                    self.st(b + i, x);
                }
            }
            STOREP_F | STOREP_ENT | STOREP_FLD | STOREP_FNC | STOREP_S | STOREP_V => {
                let x = self.ldi(b);
                let y = self.ldi(c);
                let addr = self.b.ins().iadd(x, y);
                let w = if opc == STOREP_V { 3 } else { 1 };
                let p = self.storep_ptr(s, addr, w);
                if opc == STOREP_S {
                    let v = self.ldi(a);
                    self.gc_refresh(v);
                }
                for i in 0..w as i32 {
                    let v = self.ldi(a + i);
                    self.b.ins().store(MF, v, p, i * 4);
                }
            }
            ADDRESS => {
                let e = self.ldi(a);
                let fo = self.ldi(b);
                let ef = self.p.entityfields as u32;
                self.check_edict_field(s, e, fo, ef, err::ADDR_EDICT, err::ADDR_FIELD);
                let e = self.ldi(a);
                let m = self.b.ins().imul_imm_s(e, ef as i64);
                let base = op::GLOBALSBASE.wrapping_add(self.p.numglobals as u32);
                let m = self.b.ins().iadd_imm_s(m, base as i32 as i64);
                let fo = self.ldi(b);
                let r = self.b.ins().iadd(m, fo);
                self.st(c, r);
            }
            LOAD_F | LOAD_FLD | LOAD_ENT | LOAD_FNC | LOAD_P | LOAD_S | LOAD_V => {
                let e = self.ldi(a);
                let fo = self.ldi(b);
                let ef = self.p.entityfields as u32;
                let flim = if opc == LOAD_V { ef.wrapping_sub(2) } else { ef };
                self.check_edict_field(s, e, fo, flim, err::READ_EDICT, err::READ_FIELD);
                let p = self.field_ptr(e, fo, false);
                if opc == LOAD_V {
                    for i in 0..3 {
                        let v = self.b.ins().load(I32, MF, p, i * 4);
                        self.st(c + i, v);
                    }
                } else {
                    let v = self.b.ins().load(I32, MF, p, 0);
                    self.st(c, v);
                    if opc == LOAD_S {
                        let v = self.ldi(c);
                        self.gc_refresh(v);
                    }
                }
            }
            LOAD_I => {
                let e = self.ldi(a);
                let fo = self.ldi(b);
                let p = self.field_ptr(e, fo, true);
                let v = self.b.ins().load(I32, MF, p, 0);
                self.st(c, v);
            }
            STOREP_I => {
                let x = self.ldi(b);
                let ef_ptr = self.prog_ptr(self.l.prog_edictsfields);
                let p = self.index_s(ef_ptr, x, 4);
                let v = self.ldi(a);
                self.b.ins().store(MF, v, p, 0);
            }

            IF | IFNOT => {
                let x = self.ldi(a);
                let t = self.truth(x);
                let taken = self.b.create_block();
                let fall = self.blocks[&(s + 1)];
                if opc == IF {
                    self.b.ins().brif(t, taken, &[], fall, &[]);
                } else {
                    self.b.ins().brif(t, fall, &[], taken, &[]);
                }
                self.b.switch_to_block(taken);
                self.b.seal_block(taken);
                self.jump_counted(s + b);
                return Ok(true);
            }
            GOTO => {
                self.jump_counted(s + a);
                return Ok(true);
            }
            x if (CALL0..=CALL8).contains(&x) => self.call(s, x - CALL0, a),
            DONE | RETURN => {
                self.epilogue(f, s, a);
                return Ok(true);
            }
            STATE => {
                let h = self.helper(CTX_H_STATE);
                let sv = self.b.ins().iconst(I32, s as i64);
                let ctx = self.ctx;
                self.b.ins().call_indirect(self.sigs.i32_void, h, &[ctx, sv]);
            }

            ADD_I => ibin!(iadd),
            SUB_I => ibin!(isub),
            MUL_I => ibin!(imul),
            BITAND_I => ibin!(band),
            BITOR_I => ibin!(bor),
            RSHIFT_I => ibin!(sshr),
            LSHIFT_I => ibin!(ishl),
            RSHIFT_U => ibin!(ushr),
            ADD_IF => if_f!(fadd),
            SUB_IF => if_f!(fsub),
            MUL_IF => if_f!(fmul),
            ADD_FI => fi_f!(fadd),
            SUB_FI => fi_f!(fsub),
            MUL_FI => fi_f!(fmul),
            CONV_ITOF => {
                let x = self.ldi(a);
                let r = self.itof(x);
                self.st(c, r);
            }
            CONV_FTOI => {
                let x = self.ldf(a);
                let r = self.ftoi(x);
                self.st(c, r);
            }
            BITAND_IF | BITOR_IF => {
                let x = self.ldi(a);
                let y = self.ldf(b);
                let y = self.ftoi(y);
                let r = if opc == BITAND_IF { self.b.ins().band(x, y) } else { self.b.ins().bor(x, y) };
                self.st(c, r);
            }
            BITAND_FI | BITOR_FI => {
                let x = self.ldf(a);
                let x = self.ftoi(x);
                let y = self.ldi(b);
                let r = if opc == BITAND_FI { self.b.ins().band(x, y) } else { self.b.ins().bor(x, y) };
                self.st(c, r);
            }
            GE_I => icmp_to!(IntCC::SignedGreaterThanOrEqual, b2i),
            LE_I => icmp_to!(IntCC::SignedLessThanOrEqual, b2i),
            GT_I => icmp_to!(IntCC::SignedGreaterThan, b2i),
            LT_I => icmp_to!(IntCC::SignedLessThan, b2i),
            EQ_I => icmp_to!(IntCC::Equal, b2i),
            NE_I => icmp_to!(IntCC::NotEqual, b2i),
            LE_U => icmp_to!(IntCC::UnsignedLessThanOrEqual, b2i),
            LT_U => icmp_to!(IntCC::UnsignedLessThan, b2i),
            AND_I | OR_I => {
                let x = self.ldi(a);
                let x = self.b.ins().icmp_imm_s(IntCC::NotEqual, x, 0);
                let y = self.ldi(b);
                let y = self.b.ins().icmp_imm_s(IntCC::NotEqual, y, 0);
                let r = if opc == AND_I { self.b.ins().band(x, y) } else { self.b.ins().bor(x, y) };
                let r = self.b2i(r);
                self.st(c, r);
            }
            GE_IF => if_cmp!(FloatCC::GreaterThanOrEqual),
            LE_IF => if_cmp!(FloatCC::LessThanOrEqual),
            GT_IF => if_cmp!(FloatCC::GreaterThan),
            LT_IF => if_cmp!(FloatCC::LessThan),
            EQ_IF => if_cmp!(FloatCC::Equal),
            NE_IF => if_cmp!(FloatCC::NotEqual),
            GE_FI => fi_cmp!(FloatCC::GreaterThanOrEqual),
            LE_FI => fi_cmp!(FloatCC::LessThanOrEqual),
            GT_FI => fi_cmp!(FloatCC::GreaterThan),
            LT_FI => fi_cmp!(FloatCC::LessThan),
            EQ_FI => fi_cmp!(FloatCC::Equal),
            NE_FI => fi_cmp!(FloatCC::NotEqual),
            AND_IF | OR_IF | AND_FI | OR_FI => {
                let z = self.fzero();
                let (x, y) = if opc == AND_IF || opc == OR_IF {
                    let x = self.ldi(a);
                    let x = self.b.ins().icmp_imm_s(IntCC::NotEqual, x, 0);
                    let y = self.ldf(b);
                    (x, self.b.ins().fcmp(FloatCC::NotEqual, y, z))
                } else {
                    let x = self.ldf(a);
                    let x = self.b.ins().fcmp(FloatCC::NotEqual, x, z);
                    let y = self.ldi(b);
                    (x, self.b.ins().icmp_imm_s(IntCC::NotEqual, y, 0))
                };
                let r = if opc == AND_IF || opc == AND_FI { self.b.ins().band(x, y) } else { self.b.ins().bor(x, y) };
                let r = self.b2i(r);
                self.st(c, r);
            }
            NOT_I => {
                let x = self.ldi(a);
                let r = self.b.ins().icmp_imm_s(IntCC::Equal, x, 0);
                let r = self.b2i(r);
                self.st(c, r);
            }

            GSTOREP_I | GSTOREP_F | GSTOREP_ENT | GSTOREP_FLD | GSTOREP_S | GSTOREP_FNC | GSTOREP_V => {
                let x = self.ldi(b);
                let ng = self.p.numglobals as i64;
                let le0 = self.b.ins().icmp_imm_s(IntCC::SignedLessThanOrEqual, x, 0);
                let top = if opc == GSTOREP_V { self.b.ins().iadd_imm_s(x, 2) } else { x };
                let hi = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, top, ng);
                let bad = self.b.ins().bor(le0, hi);
                self.error_if(bad, err::GSTORE, s);
                let p = self.index_s(self.globals, x, 4);
                let w = if opc == GSTOREP_V { 3 } else { 1 };
                for i in 0..w {
                    let v = self.ldi(a + i);
                    self.b.ins().store(MF, v, p, i * 4);
                }
            }
            GLOAD_I | GLOAD_F | GLOAD_FLD | GLOAD_ENT | GLOAD_S | GLOAD_FNC | GLOAD_V => {
                let x = self.ldi(a);
                let ng = self.p.numglobals as i64;
                let lt0 = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, x, 0);
                let top = if opc == GLOAD_V { self.b.ins().iadd_imm_s(x, 2) } else { x };
                let hi = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThanOrEqual, top, ng);
                let bad = self.b.ins().bor(lt0, hi);
                self.error_if(bad, err::GLOAD, s);
                let p = self.index_s(self.globals, x, 4);
                let w = if opc == GLOAD_V { 3 } else { 1 };
                for i in 0..w {
                    let v = self.b.ins().load(I32, MF, p, i * 4);
                    self.st(c + i, v);
                }
            }
            BOUNDCHECK => {
                let x = self.ldi(a);
                let lo = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, x, c as i64);
                let hi = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, x, b as i64);
                let bad = self.b.ins().bor(lo, hi);
                self.error_if(bad, err::BOUNDCHECK, s);
            }
            GLOBALADDRESS => {
                let y = self.ldi(b);
                let r = self.b.ins().iadd_imm_s(y, op::GLOBALSBASE.wrapping_add(a as u32) as i32 as i64);
                self.st(c, r);
            }
            ADD_PIW => ibin!(iadd),
            LOADA_F | LOADA_ENT | LOADA_FLD | LOADA_FNC | LOADA_I | LOADA_S | LOADA_V => {
                let y = self.ldi(b);
                let ofs = self.b.ins().iadd_imm_s(y, a as i64);
                let ng = self.p.numglobals as u32;
                let lim = if opc == LOADA_V { ng.wrapping_sub(2) } else { ng };
                let bad = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, ofs, lim as i32 as i64);
                self.error_if(bad, err::LOADA, s);
                let p = self.index_u(self.globals, ofs, 4);
                let w = if opc == LOADA_V { 3 } else { 1 };
                if opc == LOADA_S {
                    let v = self.b.ins().load(I32, MF, p, 0);
                    self.gc_refresh(v);
                }
                for i in 0..w {
                    let v = self.b.ins().load(I32, MF, p, i * 4);
                    self.st(c + i, v);
                }
            }
            LOADP_F | LOADP_ENT | LOADP_FLD | LOADP_FNC | LOADP_I | LOADP_S | LOADP_V => {
                let x = self.ldi(a);
                let y = self.ldi(b);
                let addr = self.b.ins().iadd(x, y);
                let w = if opc == LOADP_V { 3 } else { 1 };
                let p = self.loadp_ptr(s, addr, w);
                if opc == LOADP_S {
                    let v = self.b.ins().load(I32, MF, p, 0);
                    self.gc_refresh(v);
                }
                for i in 0..w as i32 {
                    let v = self.b.ins().load(I32, MF, p, i * 4);
                    self.st(c + i, v);
                }
            }
            other => return Err(format!("unsupported opcode {other} at statement {s}")),
        }
        Ok(false)
    }
}

/// Builds the IR of function `fi` into `func`.
fn build(isa: &dyn TargetIsa, p: &Prog, fi: usize, func: &mut Function, fctx: &mut FunctionBuilderContext) -> Result<(), String> {
    let f = p.funcs[fi];
    let (seen, leaders) = reachable(p, f.first_statement)?;
    let mut b = FunctionBuilder::new(func, fctx);
    let sigs = Sigs {
        native: b.import_signature(sig(&[], None)),
        error: b.import_signature(sig(&[I32, I32], None)),
        warn: b.import_signature(sig(&[I32, I32, I32], Some(I32))),
        i32_void: b.import_signature(sig(&[I32], None)),
        i32_ret: b.import_signature(sig(&[I32], Some(I32))),
        i32i32_ret: b.import_signature(sig(&[I32, I32], Some(I32))),
    };
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    b.seal_block(entry);
    let ctx = b.block_params(entry)[0];
    let prog = b.ins().load(I64, MF, ctx, CTX_PROG);
    let globals = b.ins().load(I64, MF, ctx, CTX_GLOBALS);
    let natives = b.ins().load(I64, MF, ctx, CTX_NATIVES);
    let mut blocks = BTreeMap::new();
    for &s in &leaders {
        blocks.insert(s, b.create_block());
    }
    let mut g = Gen { b, p, l: p.layout, ctx, prog, globals, natives, sigs, blocks, err_blocks: BTreeMap::new() };
    g.prologue(fi, &f);
    let first = g.blocks[&f.first_statement];
    g.b.ins().jump(first, &[]);

    let mut open = false; // current block can fall through to the next statement
    let mut prev: Option<i32> = None;
    for &s in &seen {
        if let Some(&blk) = g.blocks.get(&s) {
            if open {
                g.b.ins().jump(blk, &[]);
            }
            g.b.switch_to_block(blk);
        } else if !open || prev != Some(s - 1) {
            return Err(format!("statement {s} reached without a block"));
        }
        let terminated = g.stmt(&f, s, p.statements[s as usize])?;
        open = !terminated;
        prev = Some(s);
    }
    if open {
        return Err("function falls off its last statement".into());
    }
    g.emit_error_blocks();
    g.b.seal_all_blocks();
    g.b.finalize(isa.frontend_config());
    Ok(())
}

/// Compiles function `fi` to machine code.
pub fn compile(isa: &dyn TargetIsa, p: &Prog, fi: usize, fctx: &mut FunctionBuilderContext, cctx: &mut Context) -> Result<Code, String> {
    cctx.clear();
    cctx.func.signature = native_signature();
    cctx.func.name = UserFuncName::user(0, fi as u32);
    build(isa, p, fi, &mut cctx.func, fctx)?;
    let code = cctx.compile(isa, &mut Default::default()).map_err(|e| format!("cranelift: {:?}", e.inner))?;
    if !code.buffer.relocs().is_empty() {
        return Err("generated code needs relocations".into());
    }
    Ok(Code { bytes: code.code_buffer().to_vec() })
}
