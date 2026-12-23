// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The file system: fsys/*.rs against fs.c and filematch.c, on made-up archives and directories in a temporary
//! folder. Compared are results, everything written (packs, qfile_t with buffers and file position, lists),
//! the console output, and how much memory stays allocated.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_long, c_void, CStr, CString};
use std::hint::black_box;
use std::os::fd::IntoRawFd;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use xrs::fsys::{archive::*, lookup::*, path::*, pattern::*, read::*, search::*, strlist::*, types::*};

extern "C" {
    static mut C_fs_searchpaths: *mut SearchPath;
    static mut C_fsys_live: c_long;
    static mut C_fsys_hang: c_int;
    fn xrs_test_log_take(out: *mut u8, max: usize) -> usize;
    fn C_fsys_set(developer: c_int, mark: c_int);
    fn C_fsys_deflate(input: *const u8, n: usize, out: *mut u8, max: usize) -> c_long;
    fn C_matchpattern(a: *const c_char, b: *const c_char, ci: c_int) -> c_int;
    fn C_matchpattern_with_separator(a: *const c_char, b: *const c_char, ci: c_int, sep: *const c_char, least_one: bool) -> c_int;
    fn C_stringlistappend(l: *mut StringList, s: *const c_char);
    fn C_stringlistfreecontents(l: *mut StringList);
    fn C_stringlistsort(l: *mut StringList, uniq: bool);
    fn C_FS_LoadPackPK3(p: *const c_char) -> *mut Pack;
    fn C_FS_LoadPackPAK(p: *const c_char) -> *mut Pack;
    fn C_PK3_GetTrueFileOffset(f: *mut PackFile, p: *mut Pack) -> bool;
    fn C_FS_FileExtension(p: *const c_char) -> *const c_char;
    fn C_FS_FileWithoutPath(p: *const c_char) -> *const c_char;
    fn C_FS_SysOpen(p: *const c_char, mode: *const c_char, nonblocking: bool) -> *mut QFile;
    fn C_FS_OpenPackedFile(p: *mut Pack, i: c_int) -> *mut QFile;
    fn C_FS_CheckNastyPath(p: *const c_char, g: bool) -> c_int;
    fn C_FS_FindFile(n: *const c_char, i: *mut c_int, c: *mut *const c_char, quiet: bool) -> *mut SearchPath;
    fn C_FS_FileFromData(d: *const u8, n: usize, quiet: bool) -> *mut QFile;
    fn C_FS_Close(f: *mut QFile) -> c_int;
    fn C_FS_Read(f: *mut QFile, b: *mut c_void, n: usize) -> i64;
    fn C_FS_Getc(f: *mut QFile) -> c_int;
    fn C_FS_UnGetc(f: *mut QFile, c: u8) -> c_int;
    fn C_FS_Seek(f: *mut QFile, o: i64, w: c_int) -> c_int;
    fn C_FS_StripExtension(i: *const c_char, o: *mut c_char, n: usize);
    fn C_FS_DefaultExtension(p: *mut c_char, e: *const c_char, n: usize);
    fn C_FS_Search(p: *const c_char, ci: c_int, quiet: c_int, pack: *const c_char) -> *mut FsSearch;
    fn C_FS_IsRegisteredQuakePack(n: *const c_char) -> bool;
}

/// the reference has globals (log, search path, allocation count): one test at a time
fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// how many allocations there are
unsafe fn live() -> c_long {
    C_fsys_live
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn n(&mut self, n: usize) -> usize {
        (self.u() >> 3) as usize % n
    }
    fn pick<T: Copy>(&mut self, a: &[T]) -> T {
        a[self.n(a.len())]
    }
    fn text(&mut self, alphabet: &[u8], max: usize) -> Vec<u8> {
        (0..self.n(max + 1)).map(|_| self.pick(alphabet)).collect()
    }
}

fn log() -> Vec<u8> {
    let mut b = vec![0u8; 65536];
    let n = unsafe { xrs_test_log_take(b.as_mut_ptr(), b.len()) };
    b.truncate(n);
    b
}
fn c(s: &[u8]) -> CString {
    CString::new(s).unwrap()
}
fn same_log(what: &str, cl: &[u8]) {
    let rl = log();
    assert!(cl == rl, "{what}: C printed\n{}Rust printed\n{}", String::from_utf8_lossy(cl), String::from_utf8_lossy(&rl));
}

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("xrs-fsys-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn cpath(p: &Path) -> CString {
    c(p.to_str().unwrap().as_bytes())
}

/// every string of up to `max` characters
fn all_strings(alphabet: &[u8], max: usize, mut f: impl FnMut(&[u8])) {
    f(b"");
    for len in 1..=max {
        for mut k in 0..alphabet.len().pow(len as u32) {
            let s: Vec<u8> = (0..len)
                .map(|_| {
                    let ch = alphabet[k % alphabet.len()];
                    k /= alphabet.len();
                    ch
                })
                .collect();
            f(&s);
        }
    }
}

#[test]
fn paths() {
    let _l = lock();
    let mut results = [0; 3];
    all_strings(b"a./\\:", 7, |s| unsafe {
        let p = c(s);
        for g in [false, true] {
            let r = C_FS_CheckNastyPath(p.as_ptr(), g);
            assert_eq!(r, xrs_fs_checknastypath(p.as_ptr(), g), "{p:?} {g}");
            results[r as usize] += 1;
        }
        assert_eq!(CStr::from_ptr(C_FS_FileExtension(p.as_ptr())), CStr::from_ptr(xrs_fs_fileextension(p.as_ptr())), "{p:?}");
        assert_eq!(C_FS_FileWithoutPath(p.as_ptr()), xrs_fs_filewithoutpath(p.as_ptr()), "{p:?}");
        for size in [0, 1, 2, 4, 7, 8, 16] {
            let (mut a, mut b) = ([0x55u8; 16], [0x55u8; 16]);
            C_FS_StripExtension(p.as_ptr(), a.as_mut_ptr() as _, size);
            xrs_fs_stripextension(p.as_ptr(), b.as_mut_ptr() as _, size);
            assert_eq!(a, b, "{p:?} {size}");
            // in place, as some callers do
            for x in [&mut a, &mut b] {
                x[..s.len() + 1].copy_from_slice(p.to_bytes_with_nul());
            }
            C_FS_StripExtension(a.as_ptr() as _, a.as_mut_ptr() as _, size);
            xrs_fs_stripextension(b.as_ptr() as _, b.as_mut_ptr() as _, size);
            assert_eq!(a, b, "{p:?} {size} in place");
        }
        let mut a = [0u8; 16];
        a[..s.len()].copy_from_slice(s);
        C_FS_DefaultExtension(a.as_mut_ptr() as _, c".tga".as_ptr(), 16);
        let added = CStr::from_ptr(a.as_ptr() as _).to_bytes().len() != s.len();
        assert_eq!(added, !xrs_fs_hasextension(p.as_ptr()), "{p:?}");
    });
    assert!(results.iter().all(|&n| n > 100), "{results:?}");
}

#[test]
fn patterns() {
    let _l = lock();
    let mut matched = 0;
    let mut check = |t: &[u8], p: &[u8]| unsafe {
        let (t, p) = (c(t), c(p));
        for ci in [0, 1] {
            let r = C_matchpattern(t.as_ptr(), p.as_ptr(), ci) != 0;
            assert_eq!(r, xrs_matchpattern(t.as_ptr(), p.as_ptr(), ci != 0), "{t:?} {p:?} {ci}");
            matched += r as u32;
            for sep in [c"", c"/", c"/\\:", c"\n "] {
                for least in [false, true] {
                    let r = C_matchpattern_with_separator(t.as_ptr(), p.as_ptr(), ci, sep.as_ptr(), least) != 0;
                    assert_eq!(r, xrs_matchpattern_with_separator(t.as_ptr(), p.as_ptr(), ci != 0, sep.as_ptr(), least), "{t:?} {p:?} {ci} {sep:?} {least}");
                }
            }
        }
    };
    let mut texts = Vec::new();
    all_strings(b"aB/", 4, |s| texts.push(s.to_vec()));
    all_strings(b"ab/*?", 4, |p| texts.iter().for_each(|t| check(t, p)));
    let mut r = Rng(1);
    for _ in 0..200000 {
        let t = r.text(b"aabbAB/\\: \n\xe4", 14);
        // half the patterns made from the text, so that long ones match too
        let p = if r.n(2) == 0 {
            r.text(b"aabB/\\: *?*?\n\xe4", 9)
        } else {
            let mut p = Vec::new();
            for &ch in &t {
                match r.n(8) {
                    0 => p.push(b'?'),
                    1 => p.push(b'*'),
                    2 if p.last() == Some(&b'*') => {}
                    3 => p.extend([b'*', ch]),
                    _ => p.push(ch),
                }
            }
            p
        };
        check(&t, &p);
    }
    assert!(matched > 10000);
    // took 2^25 steps and more in the C
    let t = c(&[b'a'; 200]);
    assert!(!unsafe { xrs_matchpattern(t.as_ptr(), c(&b"*a".repeat(30).iter().copied().chain(*b"b").collect::<Vec<_>>()).as_ptr(), true) });
}

const EMPTY: StringList = StringList { maxstrings: 0, numstrings: 0, strings: null_mut() };

unsafe fn list_strings(l: &StringList) -> Vec<Vec<u8>> {
    (0..l.numstrings as usize).map(|i| CStr::from_ptr(*l.strings.add(i)).to_bytes().to_vec()).collect()
}

#[test]
fn string_lists() {
    let _l = lock();
    let mut r = Rng(2);
    unsafe {
        for round in 0..600 {
            let prefix = r.pick(&[&b""[..], b"/some/long/Directory/data/", b"x"]);
            let n = if round % 100 == 0 { 9000 } else { r.n(60) };
            let max = r.pick(&[2, 4, 20, 40]);
            let (mut a, mut b) = (EMPTY, EMPTY);
            let before = live();
            for _ in 0..n {
                let mut s: Vec<u8> = prefix.iter().map(|&ch| if r.n(9) == 0 { ch.to_ascii_uppercase() } else { ch }).collect();
                s.extend(if r.n(2) == 0 { r.text(b"aAbB", max) } else { r.text(b"aA_Zz[\xc4\xe4\x01", max) });
                let s = c(&s);
                C_stringlistappend(&mut a, s.as_ptr());
                xrs_stringlist_append(&mut b, s.as_ptr());
            }
            let uniq = r.n(2) == 0;
            let full = live();
            C_stringlistsort(&mut a, uniq);
            let sorted = live();
            xrs_stringlist_sort(&mut b, uniq);
            // what the C freed, the Rust did too
            assert_eq!(full - sorted, sorted - live());
            assert_eq!((a.maxstrings, a.numstrings), (b.maxstrings, b.numstrings));
            assert!(list_strings(&a) == list_strings(&b));
            C_stringlistfreecontents(&mut a);
            xrs_stringlist_free(&mut b);
            assert_eq!(before, live());
            assert!(b.strings.is_null() && b.numstrings == 0 && b.maxstrings == 0);
        }
    }
}

// ---- archives

#[derive(Clone)]
struct ZipFile {
    name: Vec<u8>,
    data: Vec<u8>,
    deflated: bool,
    symlink: bool,
    /// general purpose flags, external attributes
    bits: u8,
    attributes: u8,
    /// lengths of the extra field and the comment
    extra: usize,
    realsize: Option<u32>,
    /// bytes behind the compressed data that count as part of it
    trailing: usize,
}

fn file(name: &[u8], data: &[u8]) -> ZipFile {
    ZipFile { name: name.to_vec(), data: data.to_vec(), deflated: false, symlink: false, bits: 0, attributes: 0, extra: 0, realsize: None, trailing: 0 }
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; data.len() + 1000];
    let n = unsafe { C_fsys_deflate(data.as_ptr(), data.len(), out.as_mut_ptr(), out.len()) };
    out.truncate(n as usize);
    out
}

/// a zip file, and where its central directory starts
fn zip(files: &[ZipFile], garbage: usize, comment: usize) -> (Vec<u8>, usize) {
    let mut out = vec![b'#'; garbage];
    let mut dir = Vec::new();
    for f in files {
        let mut data = if f.deflated { deflate(&f.data) } else { f.data.clone() };
        data.extend(vec![0xa5; f.trailing]);
        let offset = (out.len() - garbage) as u32;
        let method = if f.deflated { 8u16 } else { 0 };
        out.extend(b"PK\x03\x04\x14\0\0\0");
        out.extend(method.to_le_bytes());
        out.extend([0; 16]);
        out.extend((f.name.len() as u16).to_le_bytes());
        out.extend((f.extra as u16).to_le_bytes());
        out.extend(&f.name);
        out.extend(vec![1; f.extra]);
        out.extend(&data);
        dir.extend(b"PK\x01\x02");
        dir.extend([20, 3, 20, 0, f.bits, 0]);
        dir.extend(method.to_le_bytes());
        dir.extend([0; 8]);
        dir.extend((data.len() as u32).to_le_bytes());
        dir.extend(f.realsize.unwrap_or(f.data.len() as u32).to_le_bytes());
        dir.extend((f.name.len() as u16).to_le_bytes());
        dir.extend((f.extra as u16).to_le_bytes());
        dir.extend((f.extra as u16 / 2).to_le_bytes());
        dir.extend([0, 0, 0, 0, f.attributes, 0]);
        dir.extend(if f.symlink { 0o120777u16 } else { 0o100644 }.to_le_bytes());
        dir.extend(offset.to_le_bytes());
        dir.extend(&f.name);
        dir.extend(vec![2; f.extra + f.extra / 2]);
    }
    let start = out.len();
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(((start - garbage) as u32).to_le_bytes());
    out.extend((comment as u16).to_le_bytes());
    out.extend(vec![b'c'; comment]);
    (out, start)
}

fn pak(files: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"PACK\0\0\0\0\0\0\0\0".to_vec();
    let mut dir = Vec::new();
    for (name, data) in files {
        let mut n = [0u8; 56];
        n[..name.len().min(56)].copy_from_slice(&name[..name.len().min(56)]);
        dir.extend(n);
        dir.extend((out.len() as u32).to_le_bytes());
        dir.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
    }
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&at.to_le_bytes());
    out[8..12].copy_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend(dir);
    out
}

fn random_name(r: &mut Rng) -> Vec<u8> {
    let mut s = Vec::new();
    for _ in 0..r.n(4) {
        s.extend(r.pick(&[&b"maps/"[..], b"Maps/", b"textures/", b"gfx/", b"a/", b"sound\\", b"x:"]));
    }
    s.extend(r.pick(&[&b"a"[..], b"b", b"file", b"File", b"a_rather_long_file_name_", b"_", b"", b"pop"]));
    s.extend(r.text(b"abAB01_", 2));
    s.extend(r.pick(&[&b".tga"[..], b".bsp", b".BSP", b"", b".lmp", b"/"]));
    match r.n(60) {
        0 => s.extend(vec![b'n'; 100 + r.n(80)]), // around both name limits
        1 => s.insert(r.n(s.len() + 1), 0),
        2 => s.extend([0xc4, 0xe4]),
        _ => {}
    }
    s
}

fn random_files(r: &mut Rng, n: usize) -> Vec<ZipFile> {
    (0..n)
        .map(|_| {
            let mut f = file(&random_name(r), &vec![b'd'; r.n(3)]);
            f.deflated = r.n(2) == 0;
            f.symlink = r.n(10) == 0;
            f.bits = r.pick(&[0, 0, 0, 0, 0, 0, 0, 0, 8, 1, 0x20]);
            f.attributes = r.pick(&[0, 0, 0, 0, 0, 0, 0, 0, 0x20, 0x10, 8]);
            f.extra = r.pick(&[0, 0, 0, 0, 5, 28]);
            f
        })
        .collect()
}

unsafe fn load_rust(path: &Path) -> *mut Pack {
    let fd = std::fs::File::open(path).unwrap().into_raw_fd();
    let ispak = path.extension().unwrap() == "pak";
    let p = if ispak { xrs_fs_loadpak(cpath(path).as_ptr(), fd) } else { xrs_fs_loadpk3(cpath(path).as_ptr(), fd, false) };
    if p.is_null() {
        libc_close(fd);
    }
    p
}
unsafe fn libc_close(fd: c_int) {
    use std::os::fd::FromRawFd;
    drop(std::fs::File::from_raw_fd(fd));
}
unsafe fn load_c(path: &Path) -> *mut Pack {
    if path.extension().unwrap() == "pak" { C_FS_LoadPackPAK(cpath(path).as_ptr()) } else { C_FS_LoadPackPK3(cpath(path).as_ptr()) }
}
unsafe fn free_pack(p: *mut Pack) {
    if !p.is_null() {
        if !(*p).files.is_null() {
            xrs_fs_free((*p).files as _);
        }
        libc_close((*p).handle);
        xrs_fs_free(p as _);
    }
}
unsafe fn files<'a>(p: *mut Pack) -> &'a mut [PackFile] {
    if (*p).numfiles <= 0 { &mut [] } else { std::slice::from_raw_parts_mut((*p).files, (*p).numfiles as usize) }
}

/// loads the archive with both, compares all of it and the messages; None if both refuse it
unsafe fn load_both(path: &Path) -> Option<(*mut Pack, *mut Pack)> {
    log();
    let a = load_c(path);
    let cl = log();
    let b = load_rust(path);
    same_log("load", &cl);
    assert_eq!(a.is_null(), b.is_null(), "{}", String::from_utf8_lossy(&cl));
    if a.is_null() {
        return None;
    }
    let (x, y) = (&*a, &*b);
    assert!(x.filename == y.filename && x.shortname == y.shortname);
    assert_eq!((x.ignorecase, x.numfiles, x.vpack, x.dlcache), (y.ignorecase, y.numfiles, y.vpack, y.dlcache));
    for (f, g) in files(a).iter().zip(files(b).iter()) {
        // the C leaves bits of other names behind the terminator
        assert_eq!(until_nul(&f.name), until_nul(&g.name));
        assert!(g.name[until_nul(&g.name).len()..].iter().all(|&ch| ch == 0));
        assert_eq!((f.flags, f.offset, f.packsize, f.realsize), (g.flags, g.offset, g.packsize, g.realsize), "{:?}", CStr::from_ptr(f.name.as_ptr() as _));
    }
    Some((a, b))
}

unsafe fn new_path(pack: *mut Pack, dir: &str, next: *mut SearchPath) -> *mut SearchPath {
    let s = Box::into_raw(Box::new(std::mem::zeroed::<SearchPath>()));
    (&mut (*s).filename)[..dir.len()].copy_from_slice(dir.as_bytes());
    (*s).pack = pack;
    (*s).next = next;
    s
}

/// where in the chain a result is (the two sides have their own)
unsafe fn position(mut chain: *mut SearchPath, p: *mut SearchPath) -> i32 {
    let mut i = 0;
    while !chain.is_null() {
        if chain == p {
            return i;
        }
        chain = (*chain).next;
        i += 1;
    }
    assert!(p.is_null());
    -1
}

unsafe fn find_both(a: *mut SearchPath, b: *mut SearchPath, name: &[u8], mark: bool) -> bool {
    let n = c(name);
    C_fs_searchpaths = a;
    C_fsys_set(1, mark as c_int);
    let (mut i, mut j) = (-7, -7);
    let (mut s, mut t) = (null(), null());
    log();
    let p = position(a, C_FS_FindFile(n.as_ptr(), &mut i, &mut s, false));
    let cl = log();
    let q = position(b, xrs_fs_findfile(b, n.as_ptr(), &mut j, &mut t, mark, true));
    same_log("find", &cl);
    assert_eq!((p, i), (q, j), "{n:?}");
    assert_eq!(s.is_null(), t.is_null());
    if !s.is_null() {
        assert_eq!(CStr::from_ptr(s), CStr::from_ptr(t));
        assert_eq!(s == n.as_ptr(), t == n.as_ptr());
    }
    assert_eq!(position(b, xrs_fs_findfile(b, n.as_ptr(), null_mut(), null_mut(), mark, false)), q);
    same_log("quiet", b"");
    p >= 0
}

#[test]
fn archives() {
    let _l = lock();
    let dir = Dir::new("archives");
    let mut r = Rng(3);
    let (mut loaded, mut refused, mut found) = (0, 0, 0);
    unsafe {
        C_fsys_set(0, 0);
        for round in 0..6000 {
            let p = dir.0.join(if round % 5 == 4 { "t.pak" } else { "t.pk3" });
            let count = r.pick(&[0, 1, 2, 5, 40, 300]);
            let count = r.n(count + 1);
            let mut bytes;
            if round % 5 == 4 {
                let l: Vec<_> = (0..count).map(|_| (random_name(&mut r), vec![1u8; r.n(3)])).collect();
                bytes = pak(&l);
                match r.n(6) {
                    0 => {
                        let i = r.n(12);
                        bytes[i] = r.pick(&[0, 1, 0x40, 0x80, 0xff]);
                    }
                    1 => bytes.truncate(r.n(bytes.len() + 1)),
                    2 => bytes[8..12].copy_from_slice(&r.pick(&[-64i32, i32::MIN, 65536 * 64, 65537 * 64, 64]).to_le_bytes()),
                    _ => {}
                }
            } else {
                let l = random_files(&mut r, count);
                let garbage = r.pick(&[0, 0, 0, 100]);
                let comment = r.pick(&[0, 0, 0, 0, 1, 1001, 1002, 1003, 65535]);
                let (b, start) = zip(&l, garbage, comment);
                bytes = b;
                let end = bytes.len() - 22 - comment;
                match r.n(6) {
                    // damage in the directory or the end record
                    0 | 1 => {
                        for _ in 0..r.n(4) + 1 {
                            let i = start + r.n(bytes.len() - start - comment);
                            bytes[i] = if r.n(2) == 0 { r.u() as u8 } else { r.pick(&[0, 1, 0x7f, 0x80, 0xff]) };
                        }
                    }
                    2 => {
                        let i = end + r.pick(&[4, 6, 10, 12, 13, 15, 16, 17, 19, 20]);
                        bytes[i] = r.pick(&[0, 1, 0x7f, 0x80, 0xff]);
                    }
                    3 if r.n(2) == 0 => bytes.truncate(r.n(bytes.len() + 1)),
                    // a second end record in the comment
                    3 if comment > 60 => {
                        let i = end + 22 + r.n(comment - 30);
                        let e = bytes[end..end + 22].to_vec();
                        bytes[i..i + 22].copy_from_slice(&e);
                    }
                    _ => {}
                }
            }
            std::fs::write(&p, &bytes).unwrap();
            let before = live();
            let Some((a, b)) = load_both(&p) else {
                refused += 1;
                // the C forgets the file list if a pk3 is broken
                C_fsys_live = before;
                continue;
            };
            loaded += 1;
            let (sa, sb) = (new_path(a, "", null_mut()), new_path(b, "", null_mut()));
            let mark = r.n(2) == 0;
            for k in 0..files(a).len().min(60) {
                let i = if files(a).len() <= 60 { k } else { r.n(files(a).len()) };
                let mut n = until_nul(&files(a)[i].name).to_vec();
                match r.n(4) {
                    0 => n.make_ascii_uppercase(),
                    1 => n.make_ascii_lowercase(),
                    2 if !n.is_empty() && r.n(3) == 0 => {
                        let j = r.n(n.len());
                        n[j] ^= r.pick(&[0x20, 0x80, 1]);
                        n.retain(|&ch| ch != 0);
                    }
                    2 if r.n(3) == 0 => n.push(b'x'),
                    _ => {}
                }
                found += find_both(sa, sb, &n, mark) as u32;
            }
            find_both(sa, sb, b"", mark);
            find_both(sa, sb, &[b'n'; 127], mark);
            find_both(sa, sb, &[b'n'; 300], mark);
            C_fs_searchpaths = sa;
            assert_eq!(C_FS_IsRegisteredQuakePack(c"".as_ptr()), xrs_fs_findinpack(b, c"gfx/pop.lmp".as_ptr()) >= 0);
            C_fsys_set(0, 0);
            // the data's true offset, twice
            for i in 0..files(a).len().min(20) * 2 {
                let i = i / 2;
                log();
                let x = C_PK3_GetTrueFileOffset(&mut files(a)[i], a);
                let cl = log();
                let y = xrs_fs_truefileoffset(&mut files(b)[i], b);
                same_log("offset", &cl);
                assert_eq!((x, files(a)[i].offset, files(a)[i].flags), (y, files(b)[i].offset, files(b)[i].flags));
            }
            drop((Box::from_raw(sa), Box::from_raw(sb)));
            free_pack(a);
            free_pack(b);
            assert_eq!(before, live());
        }
    }
    println!("{loaded} loaded, {refused} refused, {found} names found");
    assert!(loaded > 2000 && refused > 500 && found > 10000);
}

#[test]
fn many_files_and_duplicates() {
    let _l = lock();
    let dir = Dir::new("many");
    let mut r = Rng(4);
    unsafe {
        C_fsys_set(0, 0);
        for (n, distinct) in [(20000, 1 << 30), (65535, 1 << 30), (3000, 1000), (2000, 1), (500, 7)] {
            let mut l: Vec<_> = (0..n).map(|i| file(format!("Dir{}/{}file{}", r.n(9), if n == 65535 { "a_long_common_part_" } else { "" }, if distinct < n { r.n(distinct) } else { i * 7919 % 65537 }).as_bytes(), &[1])).collect();
            if n == 65535 {
                l.sort_by_key(|f| f.name.to_ascii_lowercase()); // the C would move files around for half a minute
            }
            let p = dir.0.join("m.pk3");
            std::fs::write(&p, zip(&l, 0, 0).0).unwrap();
            let (a, b) = load_both(&p).unwrap();
            let (sa, sb) = (new_path(a, "", null_mut()), new_path(b, "", null_mut()));
            for i in 0..2000 {
                assert!(find_both(sa, sb, &l[i * 31 % n].name, false));
            }
            drop((Box::from_raw(sa), Box::from_raw(sb)));
            free_pack(a);
            free_pack(b);
        }
    }
}

unsafe fn search_both(a: *mut SearchPath, b: *mut SearchPath, pattern: &[u8], packfile: Option<&[u8]>, verbose: bool) -> usize {
    let p = c(pattern);
    let pf = packfile.map(c);
    let pf = pf.as_ref().map_or(null(), |s| s.as_ptr());
    C_fs_searchpaths = a;
    C_fsys_set(verbose as c_int, 0);
    let before = live();
    log();
    let x = C_FS_Search(p.as_ptr(), 1, 0, pf);
    let cl = log();
    let y = xrs_fs_search(b, p.as_ptr(), pf, verbose);
    same_log("search", &cl);
    assert_eq!(x.is_null(), y.is_null(), "{p:?}");
    if x.is_null() {
        assert_eq!(before, live());
        return 0;
    }
    assert_eq!(before + 2, live());
    let get = |s: *mut FsSearch| {
        let s = &*s;
        let names: Vec<_> = (0..s.numfilenames as usize).map(|i| CStr::from_ptr(*s.filenames.add(i)).to_owned()).collect();
        let offsets: Vec<_> = (0..names.len()).map(|i| (*s.filenames.add(i)).offset_from(s.filenamesbuffer)).collect();
        (names, offsets, s.filenamesbuffer as usize - s as *const _ as usize)
    };
    let (gx, gy) = (get(x), get(y));
    assert_eq!(gx, gy, "{p:?}");
    xrs_fs_free(x as _);
    xrs_fs_free(y as _);
    gx.0.len()
}

#[test]
fn searches() {
    let _l = lock();
    let dir = Dir::new("search");
    let mut r = Rng(5);
    let mut total = 0;
    unsafe {
        for round in 0..60 {
            let (mut sa, mut sb) = (null_mut(), null_mut());
            for k in 0..4 {
                if r.n(3) == 0 {
                    // a directory, plain or as a virtual pack
                    let d = dir.0.join(format!("d{round}_{k}"));
                    std::fs::create_dir_all(&d).unwrap();
                    for _ in 0..r.n(30) {
                        let n = random_name(&mut r);
                        let Ok(n) = String::from_utf8(n) else { continue };
                        if n.contains('\0') || n.len() > 200 || n.is_empty() || n.starts_with('/') {
                            continue;
                        }
                        let f = d.join(&n);
                        if n.ends_with('/') {
                            let _ = std::fs::create_dir_all(&f);
                        } else {
                            let _ = std::fs::create_dir_all(f.parent().unwrap());
                            let _ = std::fs::write(&f, b"x");
                        }
                    }
                    let mut v = [null_mut::<Pack>(); 2];
                    if r.n(2) == 0 {
                        for p in &mut v {
                            *p = xrs_fs_alloc(POOL_FS, size_of::<Pack>()) as _;
                            (**p).vpack = true;
                            (**p).numfiles = -1;
                        }
                    }
                    let name = format!("{}/", d.display());
                    sa = new_path(v[0], &name, sa);
                    sb = new_path(v[1], &name, sb);
                } else {
                    let p = dir.0.join("s.pk3");
                    let n = r.n(120);
                    let l: Vec<_> = random_files(&mut r, n).into_iter().filter(|f| f.name.len() < 120).collect();
                    std::fs::write(&p, zip(&l, 0, 0).0).unwrap();
                    C_fsys_set(0, 0);
                    let Some((a, b)) = load_both(&p) else { continue };
                    for p in [a, b] {
                        (&mut (*p).shortname)[..3].copy_from_slice(&[b'p', b'0' + k as u8, 0]);
                    }
                    sa = new_path(a, "", sa);
                    sb = new_path(b, "", sb);
                }
            }
            for name in ["maps/a", "a", "gfx/pop.lmp", "file.tga", "maps", "nothing"] {
                find_both(sa, sb, name.as_bytes(), true);
            }
            find_both(sa, sb, &[b'n'; 3000], false);
            for _ in 0..60 {
                let mut p = Vec::new();
                for _ in 0..r.n(4) {
                    p.extend(r.pick(&[&b"maps/"[..], b"MAPS/", b"*/", b"m*/", b"?*/", b"gfx/", b"a/", b"*\\", b"sound\\", b"t*s/", b"*:"]));
                }
                p.extend(r.pick(&[&b"*"[..], b"*.tga", b"*.bsp", b"a*", b"", b"file.bsp", b"*a*", b"f?le*", b"?", b"maps", b".x"]));
                let only = if r.n(5) == 0 { Some(r.pick(&[&b"p1"[..], b"p2", b"zz"])) } else { None };
                total += search_both(sa, sb, &p, only, r.n(2) == 0);
            }
            for mut s in [sa, sb] {
                while !s.is_null() {
                    let b = Box::from_raw(s);
                    if !b.pack.is_null() && (*b.pack).vpack {
                        xrs_fs_free(b.pack as _);
                    } else {
                        free_pack(b.pack);
                    }
                    s = b.next;
                }
            }
        }
        // no limit but memory for the C, nothing to find
        assert!(xrs_fs_search(new_path(null_mut(), "/", null_mut()), c(&[b'a'; 9000]).as_ptr(), null(), false).is_null());
    }
    println!("{total} results");
    assert!(total > 5000);
}

// ---- open files

unsafe fn same_file(what: &str, a: *mut QFile, b: *mut QFile) {
    let (x, y) = (&*a, &*b);
    assert_eq!((x.flags, x.real_length, x.position, x.ungetc, x.buff_ind, x.buff_len), (y.flags, y.real_length, y.position, y.ungetc, y.buff_ind, y.buff_len), "{what}");
    assert!(x.buff == y.buff, "{what}: buffer");
    if x.flags & QFILE_FLAG_DATA == 0 {
        assert_eq!(xrs_fs_fd_seek(x.handle, 0, SEEK_CUR), xrs_fs_fd_seek(y.handle, 0, SEEK_CUR), "{what}: file position");
    }
    if !x.ztk.is_null() {
        let (s, t) = (&*x.ztk, &*y.ztk);
        assert_eq!((s.comp_length, s.in_ind, s.in_len, s.in_position), (t.comp_length, t.in_ind, t.in_len, t.in_position), "{what}");
        assert!(s.input == t.input, "{what}: input");
        assert_eq!((s.zstream.avail_in, s.zstream.total_in, s.zstream.total_out), (t.zstream.avail_in, t.zstream.total_in, t.zstream.total_out), "{what}");
        assert_eq!(s.zstream.next_in as usize - x.ztk as usize, t.zstream.next_in as usize - y.ztk as usize, "{what}");
    }
}

/// random reads and seeks on both files; true if the C got into its endless loop
unsafe fn exercise(r: &mut Rng, a: *mut QFile, b: *mut QFile, steps: usize) -> bool {
    let size = (*a).real_length;
    let (mut p, mut q) = (vec![0u8; 20000], vec![0u8; 20000]);
    C_fsys_hang = 0;
    for step in 0..steps {
        p.fill(0x77);
        q.fill(0x77);
        log();
        let what;
        let (x, y, cl);
        match r.n(10) {
            0..=3 => {
                let n = r.pick(&[0, 1, 7, 100, 1022, 1023, 1024, 1025, 2047, 2048, 2049, 5000, 20000]);
                what = format!("step {step} read {n}");
                x = C_FS_Read(a, p.as_mut_ptr() as _, n);
                cl = log();
                y = xrs_fs_read(b, q.as_mut_ptr() as _, n);
            }
            4..=5 => {
                what = format!("step {step} getc");
                x = C_FS_Getc(a) as i64;
                cl = log();
                y = xrs_fs_getc(b) as i64;
            }
            6 => {
                let ch = r.u() as u8;
                what = format!("step {step} ungetc");
                x = C_FS_UnGetc(a, ch) as i64;
                cl = log();
                y = C_FS_UnGetc(b, ch) as i64;
            }
            _ => {
                let whence = r.pick(&[0, 0, 1, 1, 1, 2, 3, -1]);
                let near = r.n(5000) as i64 - 2500;
                let offset = match whence {
                    0 if r.n(8) != 0 => r.n(size.max(0) as usize + 2) as i64,
                    2 => -(r.n(size.max(0) as usize + 2) as i64) + 1,
                    _ if r.n(20) == 0 => r.pick(&[i64::MAX, i64::MIN]),
                    _ => near,
                };
                what = format!("step {step} seek {offset} {whence}");
                x = C_FS_Seek(a, offset, whence) as i64;
                cl = log();
                y = xrs_fs_seek(b, offset, whence) as i64;
            }
        }
        if C_fsys_hang != 0 {
            // the same as far as the C got; it prints "can't inflate" only because the test stopped it
            log();
            assert_eq!(x, y, "{what}");
            assert!(p == q, "{what}");
            return true;
        }
        same_log(&what, &cl);
        assert_eq!(x, y, "{what}");
        assert!(p == q, "{what}: data");
        same_file(&what, a, b);
    }
    false
}

#[test]
fn reading() {
    let _l = lock();
    let dir = Dir::new("reading");
    let mut r = Rng(6);
    let mut hangs = 0;
    unsafe {
        C_fsys_set(0, 0);
        for round in 0..700 {
            let n = r.pick(&[0, 1, 500, 2048, 2049, 6000, 30000, 100000]);
            let n = r.n(n + 1);
            let data: Vec<u8> = (0..n).map(|i| if round % 3 == 0 { r.u() as u8 } else { b'a' + (i / 7 % 5) as u8 + r.n(3) as u8 }).collect();
            let before = live();
            // in memory
            let (a, b) = (C_FS_FileFromData(data.as_ptr(), n, true), C_FS_FileFromData(data.as_ptr(), n, true));
            exercise(&mut r, a, b, 40);
            C_FS_Close(a);
            C_FS_Close(b);
            // a plain file
            let p = dir.0.join("plain");
            std::fs::write(&p, &data).unwrap();
            let (a, b) = (C_FS_SysOpen(cpath(&p).as_ptr(), c"rb".as_ptr(), false), C_FS_SysOpen(cpath(&p).as_ptr(), c"rb".as_ptr(), false));
            exercise(&mut r, a, b, 60);
            C_FS_Close(a);
            C_FS_Close(b);
            // stored and deflated in a pk3, some with wrong sizes or damaged
            let mut l = vec![file(b"stored", &data), file(b"deflated", &data), file(b"z", b"behind")];
            l[1].deflated = true;
            if r.n(4) == 0 {
                l[1].trailing = r.pick(&[1, 50, 3000]);
            }
            if r.n(4) == 0 {
                l[1].realsize = Some(r.pick(&[0, n as u32 / 2, n as u32 + 1, n as u32 + 5000]));
                l[0].realsize = l[1].realsize;
            }
            let p = dir.0.join("r.pk3");
            let (mut bytes, start) = zip(&l, 0, 0);
            if r.n(4) == 0 {
                let i = r.n(start);
                bytes[i] ^= 1 << r.n(8);
            }
            std::fs::write(&p, &bytes).unwrap();
            let (pa, pb) = load_both(&p).unwrap();
            for i in 0..2 {
                if !C_PK3_GetTrueFileOffset(&mut files(pa)[i], pa) || !xrs_fs_truefileoffset(&mut files(pb)[i], pb) {
                    continue;
                }
                let (a, b) = (C_FS_OpenPackedFile(pa, i as c_int), C_FS_OpenPackedFile(pb, i as c_int));
                // a damaged header can put the data in front of the file
                assert_eq!(a.is_null(), b.is_null());
                if a.is_null() {
                    continue;
                }
                hangs += exercise(&mut r, a, b, 60) as u32;
                C_FS_Close(a);
                C_FS_Close(b);
            }
            free_pack(pa);
            free_pack(pb);
            assert_eq!(before, live());
        }
        // a pipe's length is not known (-1): nothing is read, as before
        let f = C_FS_SysOpen(c"/dev/null".as_ptr(), c"rb".as_ptr(), false);
        (*f).real_length = -1;
        let mut b = [0u8; 4000];
        assert_eq!((xrs_fs_read(f, b.as_mut_ptr() as _, 4000), xrs_fs_read(f, b.as_mut_ptr() as _, 40), xrs_fs_getc(f)), (0, 0, -1));
        C_FS_Close(f);
    }
    println!("{hangs} endless loops of the C");
    assert!(hangs > 0);
}

// ---- speed: cargo test ... --test fsys_diff -- --ignored --nocapture bench

/// alternates the two, returns the best time of each in microseconds
fn race(rounds: usize, mut x: impl FnMut(), mut y: impl FnMut()) -> (f64, f64) {
    let mut best = (f64::MAX, f64::MAX);
    for _ in 0..rounds {
        let t = Instant::now();
        x();
        best.0 = best.0.min(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        y();
        best.1 = best.1.min(t.elapsed().as_secs_f64() * 1e6);
    }
    best
}
fn report(what: &str, (x, y): (f64, f64)) {
    println!("{what:<44} C {x:>10.2} us  Rust {y:>10.2} us  {:.2}x", x / y);
}

#[test]
#[ignore]
fn bench() {
    let _l = lock();
    let dir = Dir::new("bench");
    let mut r = Rng(7);
    unsafe {
        C_fsys_set(0, 0);
        let mut chain = (null_mut(), null_mut());
        let mut names = Vec::new();
        for (what, n, shuffled) in [("map pk3, 60 files", 60, true), ("data pk3, 6000 files in order", 6000, false), ("data pk3, 6000 files, unordered", 6000, true)] {
            let mut l: Vec<_> = (0..n).map(|i| file(format!("{}/{}/some_file{:05}.{}", ["textures", "models", "sound", "gfx"][i * 4 / n], ["evil8", "trak5x", "player"][i / 7 % 3], i, ["tga", "ogg", "iqm"][i % 3]).as_bytes(), b"data")).collect();
            if shuffled {
                for i in (1..n).rev() {
                    l.swap(i, r.n(i + 1));
                }
            } else {
                l.sort_by(|a, b| a.name.cmp(&b.name));
            }
            let p = dir.0.join(format!("b{n}{shuffled}.pk3"));
            std::fs::write(&p, zip(&l, 0, 0).0).unwrap();
            report(&format!("load {what}"), race(30, || free_pack(load_c(&p)), || free_pack(load_rust(&p))));
            log();
            // a search path of 40 archives with different names
            for k in 0..if n == 60 { 38 } else { 1 } {
                for f in l.iter_mut() {
                    f.name.splice(..1, format!("{k}").into_bytes());
                }
                std::fs::write(&p, zip(&l, 0, 0).0).unwrap();
                chain.0 = new_path(load_c(&p), "", chain.0);
                chain.1 = new_path(load_rust(&p), "", chain.1);
                names.extend(l.iter().take(60).map(|f| c(&f.name)));
                names.extend((0..60).map(|i| c(format!("textures/missing{i}.tga").as_bytes())));
            }
        }
        log();
        C_fs_searchpaths = chain.0;
        report(
            &format!("{} lookups in 40 archives", names.len()),
            race(
                40,
                || names.iter().for_each(|n| _ = black_box(C_FS_FindFile(n.as_ptr(), null_mut(), null_mut(), true))),
                || names.iter().for_each(|n| _ = black_box(xrs_fs_findfile(chain.1, n.as_ptr(), null_mut(), null_mut(), false, false))),
            ),
        );
        for p in [c"0extures/*.tga", c"0extures/*/*.tga", c"*.cfg"] {
            report(&format!("search {}", p.to_str().unwrap()), race(20, || xrs_fs_free(C_FS_Search(p.as_ptr(), 1, 1, null()) as _), || xrs_fs_free(xrs_fs_search(chain.1, p.as_ptr(), null(), false) as _)));
        }
        let (t, p) = (c"textures/evil8/some_file00012.tga", c"textures/*/*.tga");
        report("matchpattern, 1000 matches", race(200, || (0..1000).for_each(|_| _ = black_box(C_matchpattern(black_box(t.as_ptr()), p.as_ptr(), 1))), || (0..1000).for_each(|_| _ = black_box(xrs_matchpattern(black_box(t.as_ptr()), p.as_ptr(), true)))));
        let (t, p) = (c"cl_particles_blood", c"r_*");
        report("matchpattern, 1000 cvars that don't match", race(200, || (0..1000).for_each(|_| _ = black_box(C_matchpattern_with_separator(black_box(t.as_ptr()), p.as_ptr(), 0, c"".as_ptr(), false))), || (0..1000).for_each(|_| _ = black_box(xrs_matchpattern_with_separator(black_box(t.as_ptr()), p.as_ptr(), false, c"".as_ptr(), false)))));
        let path = c"models/player/some_directory/erebus.iqm";
        report("FS_CheckNastyPath, 1000 times", race(200, || (0..1000).for_each(|_| _ = black_box(C_FS_CheckNastyPath(black_box(path.as_ptr()), false))), || (0..1000).for_each(|_| _ = black_box(xrs_fs_checknastypath(black_box(path.as_ptr()), false)))));
        report("FS_FileExtension, 1000 times", race(200, || (0..1000).for_each(|_| _ = black_box(C_FS_FileExtension(black_box(path.as_ptr())))), || (0..1000).for_each(|_| _ = black_box(xrs_fs_fileextension(black_box(path.as_ptr()))))));
        report("FS_FileWithoutPath, 1000 times", race(200, || (0..1000).for_each(|_| _ = black_box(C_FS_FileWithoutPath(black_box(path.as_ptr())))), || (0..1000).for_each(|_| _ = black_box(xrs_fs_filewithoutpath(black_box(path.as_ptr()))))));
        let mut out = [0u8; 128];
        let o = out.as_mut_ptr() as *mut c_char;
        report("FS_StripExtension, 1000 times", race(200, || (0..1000).for_each(|_| C_FS_StripExtension(black_box(path.as_ptr()), o, 128)), || (0..1000).for_each(|_| xrs_fs_stripextension(black_box(path.as_ptr()), o, 128))));
        let sort = |n: usize, sorter: unsafe extern "C" fn(*mut StringList, bool)| {
            let mut l = EMPTY;
            for i in 0..n {
                xrs_stringlist_append(&mut l, c(format!("/home/user/.xonotic/data/map_{}.pk3", i * 7919 % 10007).as_bytes()).as_ptr());
            }
            let t = Instant::now();
            sorter(&mut l, false);
            let t = t.elapsed().as_secs_f64() * 1e6;
            xrs_stringlist_free(&mut l);
            t
        };
        for n in [40, 3000] {
            let mut best = (f64::MAX, f64::MAX);
            for _ in 0..30 {
                best = (best.0.min(sort(n, C_stringlistsort)), best.1.min(sort(n, xrs_stringlist_sort)));
            }
            report(&format!("stringlistsort of {n}"), best);
        }
        // reading: the whole of a compressed file, and byte by byte
        let data: Vec<u8> = (0..2_000_000).map(|i| b'a' + (i / 7 % 5) as u8 + r.n(3) as u8).collect();
        let mut l = [file(b"f", &data)];
        l[0].deflated = true;
        let p = dir.0.join("big.pk3");
        std::fs::write(&p, zip(&l, 0, 0).0).unwrap();
        let k = load_c(&p);
        let mut buf = vec![0u8; data.len()];
        let b = buf.as_mut_ptr() as *mut c_void;
        let open = || C_FS_OpenPackedFile(k, 0);
        let whole = |read: unsafe extern "C" fn(*mut QFile, *mut c_void, usize) -> i64| {
            let f = open();
            assert_eq!(read(f, b, 2_000_000), 2_000_000);
            C_FS_Close(f);
        };
        report("FS_Read of 2 MB deflated", race(15, || whole(C_FS_Read), || whole(xrs_fs_read)));
        let bytes = |get: unsafe extern "C" fn(*mut QFile) -> c_int| {
            let f = open();
            for _ in 0..200_000 {
                black_box(get(f));
            }
            C_FS_Close(f);
        };
        report("FS_Getc of 200 kB", race(20, || bytes(C_FS_Getc), || bytes(xrs_fs_getc)));
    }
}
