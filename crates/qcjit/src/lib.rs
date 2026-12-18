// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! qcjit: native code for QuakeC.
//!
//! When the engine loads a progs.dat (server, client CSQC or menu), it hands the converted statements to
//! [`xrs_qc_compile`]. Every QuakeC function is translated to machine code with Cranelift (in parallel), or
//! loaded from the on-disk cache when this exact progs was compiled before. The engine then calls the native
//! functions instead of interpreting, with bit-identical results (see `codegen.rs`). If anything is not
//! supported the whole progs stays on the C interpreter.

pub mod abi;
mod cache;
mod codegen;
mod codemem;
mod ops;

use abi::{FuncDesc, Input, Layout, Statement, ABI_VERSION};
use codemem::CodeMem;
use cranelift_codegen::settings::{self, Configurable};
use sha2::{Digest, Sha256};
use std::ffi::CStr;
use std::os::raw::c_char;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Changes whenever generated code could differ for the same input (part of the cache key).
/// Bump the cgN part on every change to codegen.rs.
const COMPILER_ID: &str = concat!("qcjit-", env!("CARGO_PKG_VERSION"), "-cg4-x86_64-sse2");

/// Owns the executable code of one loaded progs.
pub struct Handle {
    _mem: CodeMem,
}

fn make_isa() -> Result<cranelift_codegen::isa::OwnedTargetIsa, String> {
    let mut f = settings::builder();
    let set = |f: &mut settings::Builder, k: &str, v: &str| f.set(k, v).map_err(|e| format!("{k}: {e}"));
    set(&mut f, "opt_level", "speed")?;
    set(&mut f, "enable_verifier", "true")?;
    set(&mut f, "preserve_frame_pointers", "true")?;
    // Baseline x86-64 only (no AVX/FMA): same results on every CPU, and the cache stays valid when copied.
    cranelift_codegen::isa::lookup_by_name("x86_64")
        .map_err(|e| e.to_string())?
        .finish(settings::Flags::new(f))
        .map_err(|e| e.to_string())
}

fn cache_key(layout: &Layout, p: &codegen::Prog) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(COMPILER_ID.as_bytes());
    h.update(layout.as_bytes());
    h.update(p.numglobals.to_le_bytes());
    h.update(p.entityfields.to_le_bytes());
    h.update((p.statements.len() as u32).to_le_bytes());
    for s in p.statements {
        h.update(s.op.to_le_bytes());
        for o in s.operand {
            h.update(o.to_le_bytes());
        }
    }
    h.update((p.funcs.len() as u32).to_le_bytes());
    for f in p.funcs {
        for x in [f.first_statement, f.parm_start, f.locals, f.numparms] {
            h.update(x.to_le_bytes());
        }
        h.update(f.parm_size);
    }
    h.finalize().into()
}

fn wanted(fi: usize, f: &FuncDesc) -> bool {
    fi != 0 && f.first_statement >= 0
}

/// Compiles every function, `threads` at a time.
fn compile_all(p: &codegen::Prog, threads: usize) -> Result<cache::Blob, String> {
    let isa = make_isa()?;
    let n = p.funcs.len();
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Vec<u8>>>> = Mutex::new(vec![None; n]);
    let error: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| {
                let mut fctx = cranelift_frontend::FunctionBuilderContext::new();
                let mut cctx = cranelift_codegen::Context::new();
                loop {
                    let fi = next.fetch_add(1, Ordering::Relaxed);
                    if fi >= n || error.lock().unwrap().is_some() {
                        break;
                    }
                    if !wanted(fi, &p.funcs[fi]) {
                        continue;
                    }
                    match codegen::compile(&*isa, p, fi, &mut fctx, &mut cctx) {
                        Ok(c) => results.lock().unwrap()[fi] = Some(c.bytes),
                        Err(e) => {
                            *error.lock().unwrap() = Some(format!("function {fi}: {e}"));
                            break;
                        }
                    }
                }
            });
        }
    });
    if let Some(e) = error.into_inner().unwrap() {
        return Err(e);
    }
    let mut offsets = vec![cache::NONE; n];
    let mut code = Vec::new();
    for (fi, r) in results.into_inner().unwrap().into_iter().enumerate() {
        if let Some(bytes) = r {
            while code.len() % 16 != 0 {
                code.push(0xcc); // int3 padding
            }
            offsets[fi] = code.len() as u32;
            code.extend_from_slice(&bytes);
        }
    }
    Ok(cache::Blob { offsets, code })
}

fn write_log(log: *mut c_char, loglen: usize, msg: &str) {
    if log.is_null() || loglen == 0 {
        return;
    }
    let b = msg.as_bytes();
    let n = b.len().min(loglen - 1);
    // SAFETY: caller provides a buffer of `loglen` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(b.as_ptr(), log as *mut u8, n);
        *log.add(n) = 0;
    }
}

unsafe fn compile_impl(layout: &Layout, input: &Input, natives_out: *mut usize) -> Result<(Handle, String), String> {
    if layout.abi_version != ABI_VERSION {
        return Err(format!("ABI version {} != {}", layout.abi_version, ABI_VERSION));
    }
    if input.statements.is_null() || input.funcs.is_null() || natives_out.is_null() || input.numstatements <= 0 || input.numfunctions <= 0 {
        return Err("empty progs".into());
    }
    let statements: &[Statement] = std::slice::from_raw_parts(input.statements, input.numstatements as usize);
    let funcs: &[FuncDesc] = std::slice::from_raw_parts(input.funcs, input.numfunctions as usize);
    let p = codegen::Prog { statements, funcs, numglobals: input.numglobals, entityfields: input.entityfields, layout: *layout };
    let n = funcs.len();

    let dir = if input.cache_dir.is_null() { None } else { CStr::from_ptr(input.cache_dir).to_str().ok().map(Path::new) };
    let key = cache_key(layout, &p);
    let file = dir.map(|d| cache::path(d, &key));
    let t0 = std::time::Instant::now();
    let (blob, how) = match file.as_deref().and_then(|f| cache::load(f, n)) {
        Some(b) => (b, "loaded from cache"),
        None => {
            let threads = if input.threads > 0 {
                input.threads as usize
            } else {
                std::thread::available_parallelism().map(|x| x.get()).unwrap_or(1).min(8)
            };
            let b = compile_all(&p, threads)?;
            let how = match &file {
                Some(f) => match cache::store(f, &b) {
                    Ok(()) => "compiled, cached",
                    Err(_) => "compiled, cache not writable",
                },
                None => "compiled",
            };
            (b, how)
        }
    };
    let mem = CodeMem::new(&blob.code)?;
    let out = std::slice::from_raw_parts_mut(natives_out, n);
    let mut count = 0;
    for (fi, &o) in blob.offsets.iter().enumerate() {
        out[fi] = if o == cache::NONE {
            0
        } else {
            count += 1;
            mem.base() + o as usize
        };
    }
    let msg = format!("{count} functions, {} KB native code, {how} in {:.0} ms", blob.code.len() / 1024, t0.elapsed().as_secs_f64() * 1000.0);
    Ok((Handle { _mem: mem }, msg))
}

/// Compiles (or loads from cache) all QuakeC functions of a progs.
/// On success fills `natives_out[0..numfunctions]` with entry points (0 for builtins) and returns a handle that
/// owns the code; returns null on failure. `log` receives a one-line message either way.
///
/// # Safety
/// All pointers must be valid as described in `abi.rs`; `natives_out` has `input.numfunctions` entries.
#[no_mangle]
pub unsafe extern "C" fn xrs_qc_compile(layout: *const Layout, input: *const Input, natives_out: *mut usize, log: *mut c_char, loglen: usize) -> *mut Handle {
    if layout.is_null() || input.is_null() {
        return std::ptr::null_mut();
    }
    let r = std::panic::catch_unwind(|| compile_impl(&*layout, &*input, natives_out));
    match r {
        Ok(Ok((h, msg))) => {
            write_log(log, loglen, &msg);
            Box::into_raw(Box::new(h))
        }
        Ok(Err(e)) => {
            write_log(log, loglen, &e);
            std::ptr::null_mut()
        }
        Err(_) => {
            write_log(log, loglen, "compiler panicked");
            std::ptr::null_mut()
        }
    }
}

/// Frees the code of a progs. No native function of it may be running or called afterwards.
///
/// # Safety
/// `h` must come from `xrs_qc_compile` and not have been freed.
#[no_mangle]
pub unsafe extern "C" fn xrs_qc_free(h: *mut Handle) {
    if !h.is_null() {
        drop(Box::from_raw(h));
    }
}
