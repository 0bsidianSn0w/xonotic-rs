// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! On-disk cache of compiled progs, so each distinct progs (per engine build) is compiled only once.
//!
//! File `<dir>/<key>.qcn`, key = SHA-256 of everything that affects the generated code. Layout:
//!   magic "XRSQCN01" | u32 numfunctions | u64 code_len | numfunctions * u32 offset (u32::MAX = none)
//!   | code bytes | SHA-256 of all preceding bytes
//! A file that is truncated, corrupt or for different inputs fails validation and is simply recompiled.
//! Written to a temporary file and renamed, so readers never see a partial file.

use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 8] = b"XRSQCN01";
pub const NONE: u32 = u32::MAX;

pub struct Blob {
    pub offsets: Vec<u32>,
    pub code: Vec<u8>,
}

pub fn path(dir: &Path, key: &[u8; 32]) -> PathBuf {
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    dir.join(format!("{hex}.qcn"))
}

pub fn load(file: &Path, numfunctions: usize) -> Option<Blob> {
    let data = fs::read(file).ok()?;
    if data.len() < 8 + 4 + 8 + 32 || &data[..8] != MAGIC {
        return None;
    }
    let (body, sum) = data.split_at(data.len() - 32);
    if Sha256::digest(body).as_slice() != sum {
        return None;
    }
    let n = u32::from_le_bytes(body[8..12].try_into().ok()?) as usize;
    let code_len = u64::from_le_bytes(body[12..20].try_into().ok()?) as usize;
    if n != numfunctions || body.len() != 20usize.checked_add(n.checked_mul(4)?)?.checked_add(code_len)? {
        return None;
    }
    let mut offsets = Vec::with_capacity(n);
    for i in 0..n {
        let o = u32::from_le_bytes(body[20 + i * 4..24 + i * 4].try_into().ok()?);
        if o != NONE && o as usize >= code_len {
            return None;
        }
        offsets.push(o);
    }
    Some(Blob { offsets, code: body[20 + n * 4..].to_vec() })
}

pub fn store(file: &Path, blob: &Blob) -> std::io::Result<()> {
    let dir = file.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut body = Vec::with_capacity(20 + blob.offsets.len() * 4 + blob.code.len() + 32);
    body.extend_from_slice(MAGIC);
    body.extend_from_slice(&(blob.offsets.len() as u32).to_le_bytes());
    body.extend_from_slice(&(blob.code.len() as u64).to_le_bytes());
    for o in &blob.offsets {
        body.extend_from_slice(&o.to_le_bytes());
    }
    body.extend_from_slice(&blob.code);
    let sum = Sha256::digest(&body);
    body.extend_from_slice(&sum);
    let tmp = file.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&body)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, file).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}
