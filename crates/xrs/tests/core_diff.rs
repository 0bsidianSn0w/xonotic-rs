// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The search path, opening, writing and loading files, game directories, deflate: fs.c twice, as the original and
//! with the port, each with a directory of its own that has the same files. Compared are results, the console output,
//! the files afterwards, and that the port frees all of its memory. (The inside of archives, FS_Read and FS_Search have
//! their own tests in fsys_diff.rs.)
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_long, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;
use xrs::fsys::types::QFile;

type Str = *const c_char;

/// the table of core_harness.c
#[repr(C)]
struct Api {
    init: unsafe extern "C" fn(Str, Str, Str, Str),
    set: unsafe extern "C" fn(c_int, c_int, c_int, c_int, c_int, c_int, Str),
    self_pack: unsafe extern "C" fn(Str),
    shutdown: unsafe extern "C" fn(),
    command: unsafe extern "C" fn(c_int, c_int, *const Str),
    set_game_dirs: unsafe extern "C" fn(c_int, *const Str, bool, bool) -> c_int,
    game_dirs: unsafe extern "C" fn(c_int) -> Str,
    all_game_dirs: unsafe extern "C" fn(c_int, c_int) -> Str,
    missing: unsafe extern "C" fn(Str) -> bool,
    game_dir: unsafe extern "C" fn() -> Str,
    convert_wad3: unsafe extern "C" fn(*mut u8, c_int) -> *mut u8,
    image_size: unsafe extern "C" fn(*mut c_int, *mut c_int, bool),
    free: unsafe extern "C" fn(*mut c_void),
    file_from_data: unsafe extern "C" fn(*const u8, usize) -> *mut QFile,
    rescan: unsafe extern "C" fn(),
    add_pack: unsafe extern "C" fn(Str, *mut bool, bool, bool) -> bool,
    unload_dlcache: unsafe extern "C" fn(),
    check_game_dir: unsafe extern "C" fn(Str) -> Str,
    sys_open: unsafe extern "C" fn(Str, Str, bool) -> *mut QFile,
    open_real: unsafe extern "C" fn(Str, Str, bool) -> *mut QFile,
    open_virtual: unsafe extern "C" fn(Str, bool) -> *mut QFile,
    close: unsafe extern "C" fn(*mut QFile) -> c_int,
    remove_on_close: unsafe extern "C" fn(*mut QFile),
    read: unsafe extern "C" fn(*mut QFile, *mut u8, usize) -> i64,
    write: unsafe extern "C" fn(*mut QFile, *const u8, usize) -> i64,
    getc: unsafe extern "C" fn(*mut QFile) -> c_int,
    ungetc: unsafe extern "C" fn(*mut QFile, u8) -> c_int,
    seek: unsafe extern "C" fn(*mut QFile, i64, c_int) -> c_int,
    tell: unsafe extern "C" fn(*mut QFile) -> i64,
    size: unsafe extern "C" fn(*mut QFile) -> i64,
    print: unsafe extern "C" fn(*mut QFile, Str) -> c_int,
    load: unsafe extern "C" fn(Str, *mut c_void, bool, *mut i64) -> *mut u8,
    sys_load: unsafe extern "C" fn(Str, *mut c_void, bool, *mut i64) -> *mut u8,
    write_blocks: unsafe extern "C" fn(Str, *const *const u8, *const i64, usize) -> bool,
    file_type: unsafe extern "C" fn(Str) -> c_int,
    exists: unsafe extern "C" fn(Str) -> Str,
    which_pack: unsafe extern "C" fn(Str) -> Str,
    crc: unsafe extern "C" fn(Str, *mut usize) -> c_int,
    deflate: unsafe extern "C" fn(*const u8, usize, *mut usize, c_int, *mut c_void) -> *mut u8,
    inflate: unsafe extern "C" fn(*const u8, usize, *mut usize, *mut c_void) -> *mut u8,
    sanitize: unsafe extern "C" fn(*mut c_char),
    create_path: unsafe extern "C" fn(*mut c_char),
    nasty: unsafe extern "C" fn(Str, bool) -> c_int,
    wad_unload: unsafe extern "C" fn(),
    wad_lump: unsafe extern "C" fn(Str, *mut i64) -> *mut u8,
    wad_load: unsafe extern "C" fn(*mut c_char, c_int),
    wad_texture: unsafe extern "C" fn(*mut c_char) -> *mut u8,
}

extern "C" {
    fn coreref_Core_H_Api() -> *const Api;
    fn corexrs_Core_H_Api() -> *const Api;
    static mut coreref_Core_hang: c_int;
    static mut C_fsys_live: c_long;
    fn coreref_towtf8(wstr: *const u16, wlen: c_int, str: *mut c_char, maxlen: c_int) -> c_int;
    fn coreref_fromwtf8(str: *const c_char, len: c_int, wstr: *mut u16, maxwlen: c_int) -> c_int;
    fn xrs_test_log_take(out: *mut u8, max: usize) -> usize;
    fn C_fsys_deflate(input: *const u8, n: usize, out: *mut u8, max: usize) -> c_long;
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
    fn one_in(&mut self, n: usize) -> bool {
        self.n(n) == 0
    }
    fn pick<T: Copy>(&mut self, a: &[T]) -> T {
        a[self.n(a.len())]
    }
    fn data(&mut self, n: usize) -> Vec<u8> {
        // some of it random, some that can be compressed
        let random = self.one_in(3);
        (0..n).map(|i| if random { self.u() as u8 } else { b'a' + (i / 9 % 5) as u8 + self.n(3) as u8 }).collect()
    }
}

fn c(s: &[u8]) -> CString {
    CString::new(s.split(|&c| c == 0).next().unwrap()).unwrap()
}
fn log() -> Vec<u8> {
    let mut b = vec![0u8; 65536];
    let n = unsafe { xrs_test_log_take(b.as_mut_ptr(), b.len()) };
    b.truncate(n);
    b
}
unsafe fn text(s: Str) -> Option<Vec<u8>> {
    (!s.is_null()).then(|| CStr::from_ptr(s).to_bytes().to_vec())
}

/// one of the two: its functions and its directory
struct Side {
    api: &'static Api,
    root: PathBuf,
    /// what tells the two apart in paths
    letter: u8,
}
impl std::ops::Deref for Side {
    type Target = Api;
    fn deref(&self) -> &Api {
        self.api
    }
}
impl Side {
    /// text with this side's directory and prefix replaced
    fn neutral(&self, s: Vec<u8>) -> Vec<u8> {
        let root = self.root.to_str().unwrap().as_bytes();
        let mut out = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            if s[i..].starts_with(root) {
                out.extend(&root[..root.len() - 1]);
                out.push(b'@');
                i += root.len();
            } else if s[i..].starts_with(b"coreref_") || s[i..].starts_with(b"corexrs_") {
                // the name of a function in a warning
                i += 8;
            } else {
                out.push(s[i]);
                i += 1;
            }
        }
        out
    }
    fn path(&self, name: &str) -> CString {
        CString::new(format!("{}/{name}", self.root.display())).unwrap()
    }
}

struct Pair {
    sides: [Side; 2],
    top: PathBuf,
    what: String,
    /// check that the port leaves no more allocated than the C
    memory: bool,
    /// how much both have allocated since the start
    totals: std::cell::Cell<[c_long; 2]>,
    _lock: MutexGuard<'static, ()>,
}
impl Pair {
    fn new(name: &str) -> Pair {
        static LOCK: Mutex<()> = Mutex::new(());
        let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let top = std::env::temp_dir().join(format!("xrs-core-{}-{name}", std::process::id()));
        let side = |letter: u8, api: *const Api| {
            let root = top.join((letter as char).to_string());
            std::fs::create_dir_all(&root).unwrap();
            Side { api: unsafe { &*api }, root, letter }
        };
        let sides = unsafe { [side(b'A', coreref_Core_H_Api()), side(b'B', corexrs_Core_H_Api())] };
        log();
        Pair { sides, top, what: String::new(), memory: true, totals: Default::default(), _lock: lock }
    }
    fn write(&self, name: &str, data: &[u8]) {
        for s in &self.sides {
            let p = s.root.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, data).unwrap();
        }
    }
    /// calls `f` for both and compares what it returns, what it prints and what it leaves allocated
    fn both<T: PartialEq + std::fmt::Debug>(&self, f: impl Fn(&Side) -> T) -> T {
        let what = &self.what;
        let run = |s: &Side| unsafe {
            let live = C_fsys_live;
            let r = f(s);
            let live = C_fsys_live - live;
            (r, s.neutral(log()), live)
        };
        unsafe { coreref_Core_hang = 0 };
        let a = run(&self.sides[0]);
        let b = run(&self.sides[1]);
        let t = self.totals.get();
        self.totals.set([t[0] + a.2, t[1] + b.2]);
        let hang = unsafe { coreref_Core_hang != 0 };
        assert!(a.0 == b.0, "{what}: C {:.300?}\nRust {:.300?}\nC printed {}", a.0, b.0, String::from_utf8_lossy(&a.1));
        // (stopping the endless loop makes the C print something)
        assert!(hang || a.1 == b.1, "{what}: C printed\n{}\nRust printed\n{}", String::from_utf8_lossy(&a.1), String::from_utf8_lossy(&b.1));
        // (the C forgets the list of files of a broken pk3, and with each rescan a list of names)
        assert!(!self.memory || a.2 >= b.2, "{what}: allocations {} {}, printed\n{}", a.2, b.2, String::from_utf8_lossy(&a.1));
        a.0
    }
    fn set(&self, r: &mut Rng, parm: Option<&'static CStr>) {
        let (extra, loading, loadfile, mark, unload) = (r.n(2), r.n(2), r.n(2), r.one_in(3), !r.one_in(4));
        let width = r.pick(&[0, 10, 40, 78, 200, 20000]);
        for s in &self.sides {
            unsafe { (s.set)(extra as c_int, loading as c_int, loadfile as c_int, mark as c_int, unload as c_int, width, parm.map_or(null(), |p| p.as_ptr())) };
        }
    }
    /// that both directories have the same files now
    fn same_files(&self) {
        let trees = [0, 1].map(|i| {
            let mut v = Vec::new();
            tree(&self.sides[i].root, &self.sides[i].root, &mut v);
            v.sort();
            v
        });
        assert!(trees[0] == trees[1], "{}: files\n{:?}\n{:?}", self.what, names(&trees[0]), names(&trees[1]));
    }
}
impl Drop for Pair {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.top);
    }
}
type Tree = Vec<(PathBuf, Option<Vec<u8>>)>;
fn names(t: &Tree) -> Vec<(&Path, usize)> {
    t.iter().map(|(p, d)| (p.as_path(), d.as_ref().map_or(0, |d| d.len()))).collect()
}
fn tree(root: &Path, dir: &Path, out: &mut Tree) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.strip_prefix(root).unwrap().to_path_buf();
        if p.is_dir() {
            out.push((name, None));
            tree(root, &p, out);
        } else {
            out.push((name, Some(std::fs::read(&p).unwrap())));
        }
    }
}

// ---- archives

struct ZipFile {
    name: Vec<u8>,
    data: Vec<u8>,
    deflated: bool,
    symlink: bool,
    /// how much longer than it is the file is said to be
    longer: i32,
    /// bytes behind the compressed data that count as part of it
    trailing: usize,
}
fn file(name: &[u8], data: &[u8]) -> ZipFile {
    ZipFile { name: name.to_vec(), data: data.to_vec(), deflated: false, symlink: false, longer: 0, trailing: 0 }
}
fn deflate(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; data.len() + 1000];
    let n = unsafe { C_fsys_deflate(data.as_ptr(), data.len(), out.as_mut_ptr(), out.len()) };
    out.truncate(n as usize);
    out
}
fn zip(files: &[ZipFile]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut dir = Vec::new();
    for f in files {
        let mut data = if f.deflated { deflate(&f.data) } else { f.data.clone() };
        data.extend(vec![0xa5; f.trailing]);
        let offset = out.len() as u32;
        let method = if f.deflated { 8u16 } else { 0 };
        out.extend(b"PK\x03\x04\x14\0\0\0");
        out.extend(method.to_le_bytes());
        out.extend([0; 16]);
        out.extend((f.name.len() as u16).to_le_bytes());
        out.extend([0; 2]);
        out.extend(&f.name);
        out.extend(&data);
        dir.extend(b"PK\x01\x02\x14\x03\x14\0\0\0");
        dir.extend(method.to_le_bytes());
        dir.extend([0; 8]);
        dir.extend((data.len() as u32).to_le_bytes());
        dir.extend((f.data.len() as i32 + f.longer).max(0).to_le_bytes());
        dir.extend((f.name.len() as u16).to_le_bytes());
        dir.extend([0; 10]);
        dir.extend(if f.symlink { 0o120777u16 } else { 0o100644 }.to_le_bytes());
        dir.extend(offset.to_le_bytes());
        dir.extend(&f.name);
    }
    let start = out.len();
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend((start as u32).to_le_bytes());
    out.extend([0; 2]);
    out
}
fn pak(files: &[ZipFile]) -> Vec<u8> {
    let mut out = b"PACK\0\0\0\0\0\0\0\0".to_vec();
    let mut dir = Vec::new();
    for f in files {
        let mut n = [0u8; 56];
        let len = f.name.len().min(56);
        n[..len].copy_from_slice(&f.name[..len]);
        dir.extend(n);
        dir.extend((out.len() as u32).to_le_bytes());
        dir.extend((f.data.len() as u32).to_le_bytes());
        out.extend(&f.data);
    }
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&at.to_le_bytes());
    out[8..12].copy_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend(dir);
    out
}

const FILES: &[&str] = &[
    "a.txt", "maps/m1.bsp", "maps/M2.bsp", "gfx/pop.lmp", "gfx/deep/er/x.tga", "gfx/deep/er/y.tga", "scripts/s.shader", "big.dat", "link", "maps/link", "gfx/deep/link", "loop1", "loop2", "empty", "x",
];
const TARGETS: &[&str] = &[
    "a.txt", "../a.txt", "../../a.txt", "../../../../a.txt", "../maps/m1.bsp", "deep/er/x.tga", "er/x.tga", "loop1", "loop2", "link", "../link", "maps/link", "/etc/passwd", "..", "../", "a/../../b", "a\\b", "c:x", "", "./x", "a//b", "nowhere", "a.txt\0b",
];

/// the content of a directory of the search path or an archive
fn content(r: &mut Rng, archive: bool) -> Vec<ZipFile> {
    (0..r.n(12))
        .map(|_| {
            let mut name = r.pick(FILES).as_bytes().to_vec();
            if archive && r.one_in(6) {
                name.make_ascii_uppercase();
            }
            let n = r.pick(&[0, 1, 30, 1000, 3000, 70000, 200000]);
            let n = r.n(n + 1);
            let mut f = file(&name, &r.data(n));
            if archive {
                f.deflated = !r.one_in(3);
                f.symlink = name.to_ascii_lowercase().windows(4).any(|w| w == b"link" || w == b"loop") || r.one_in(30);
                if f.symlink {
                    f.data = r.pick(TARGETS).as_bytes().to_vec();
                    if r.one_in(12) {
                        f.data = [&b"../"[..], &vec![b'n'; 100 + r.n(60)]].concat()[r.pick(&[0, 3])..].to_vec();
                    }
                }
                if r.one_in(12) {
                    f.longer = r.pick(&[-1, 1, 5, -400, 3000]);
                }
                f.trailing = r.pick(&[0, 0, 0, 0, 1, 5000]);
            }
            f
        })
        .collect()
}

const GAMES: &[&str] = &["data", "Mod1", "mod2", "mod3", "empty", "nothing", "docs"];

/// makes the two directories with all kinds of archives, some of them damaged
fn fill(p: &Pair, r: &mut Rng) {
    for base in ["base", "user"] {
        for game in GAMES {
            if *game == "nothing" || (base == "user" && r.one_in(2)) {
                continue;
            }
            let at = |name: &str| format!("{base}/{game}/{name}");
            for s in &p.sides {
                std::fs::create_dir_all(s.root.join(at(""))).unwrap();
            }
            if *game == "empty" {
                continue;
            }
            p.write(&at("only.cfg"), b"// something\n");
            if r.one_in(2) {
                let n = r.pick(&[0, 1, 20, 8190, 8191, 9000]);
                p.write(&at("modinfo.txt"), &r.data(n));
            }
            for f in content(r, false) {
                // (a plain file can be in the way of a directory)
                p.write(&at(std::str::from_utf8(&f.name).unwrap()), &f.data);
            }
            for _ in 0..r.n(7) {
                let name = format!("{}{}", r.pick(&["pak0", "Pak1", "zz", "b", "dl"]), r.pick(&[".pk3", ".PK3", ".pak", ".dpk", ".obb", ".pk3dir", ".dpkdir", ".zip"]));
                if name.ends_with("dir") {
                    for f in content(r, false) {
                        p.write(&at(&format!("{name}/{}", std::str::from_utf8(&f.name).unwrap())), &f.data);
                    }
                    continue;
                }
                let files = content(r, true);
                let mut data = if name.ends_with("pak") { pak(&files) } else { zip(&files) };
                if r.one_in(3) {
                    for _ in 0..r.pick(&[1, 3, 20]) {
                        let i = r.n(data.len());
                        data[i] = r.u() as u8;
                    }
                }
                if r.one_in(20) {
                    data.truncate(r.n(data.len()));
                }
                p.write(&at(&name), &data);
            }
        }
    }
}

/// archives that aren't mounted with their directory
const DOWNLOADS: &[&str] = &["dlcache/a.pk3", "dlcache/b.pk3", "dlcache/c.pak", "dlcache/d.dpk", "dlcache/e.pk3dir"];
fn fill_downloads(p: &Pair, r: &mut Rng) {
    for game in ["data", "Mod1", "mod2"] {
        for name in DOWNLOADS {
            if name.ends_with("dir") {
                p.write(&format!("base/{game}/{name}/a.txt"), b"from a directory");
                continue;
            }
            let files = content(r, true);
            let mut data = if name.ends_with("pak") { pak(&files) } else { zip(&files) };
            if r.one_in(6) {
                data.truncate(r.n(data.len()));
            }
            p.write(&format!("base/{game}/{name}"), &data);
        }
    }
}

fn random_name(r: &mut Rng) -> CString {
    let mut s = match r.n(12) {
        0 => {
            let n = r.n(9);
            (0..n).map(|_| r.pick(b"a./\\:.~")).collect()
        }
        1 => r.pick(&["pak0.pk3", "pak0.pk3dir", "zz.dpkdir", "only.cfg", "modinfo.txt", "maps", "gfx/deep", "", "b.pak/a.txt"]).as_bytes().to_vec(),
        2 => [r.pick(TARGETS), "x"].concat().into_bytes(),
        3 if r.one_in(4) => vec![b'l'; r.pick(&[126, 127, 128, 300, 4000, 5000])],
        _ => r.pick(FILES).as_bytes().to_vec(),
    };
    if r.one_in(6) {
        s.make_ascii_uppercase();
    }
    c(&s)
}

/// the same calls on a file of both sides, then closes it
fn exercise(p: &mut Pair, r: &mut Rng, files: [*mut QFile; 2], steps: usize) {
    let of = |s: &Side| files[(s.letter - b'A') as usize];
    let what = p.what.clone();
    for step in 0..steps {
        let n = r.pick(&[0usize, 1, 3, 100, 1023, 1024, 2047, 2048, 5000, 100000]);
        let op = r.n(10);
        p.what = format!("{what}: step {step} op {op} {n}");
        unsafe {
            match op {
                0..=2 => {
                    p.both(|s| {
                        let mut b = vec![0u8; n];
                        ((s.read)(of(s), b.as_mut_ptr(), n), b)
                    });
                }
                3 | 4 => {
                    let d = r.data(n);
                    p.both(|s| (s.write)(of(s), d.as_ptr(), n));
                }
                5 => {
                    let t = c(&r.data(n));
                    p.both(|s| (s.print)(of(s), t.as_ptr()));
                }
                6 => {
                    p.both(|s| (s.getc)(of(s)));
                }
                7 => {
                    p.both(|s| (s.ungetc)(of(s), b'!'));
                }
                _ => {
                    let (offset, whence) = (r.n(6000) as i64 - 2000, r.n(4) as c_int);
                    p.both(|s| (s.seek)(of(s), offset, whence));
                }
            }
            p.both(|s| ((s.tell)(of(s)), (s.size)(of(s))));
        }
        if unsafe { coreref_Core_hang } != 0 {
            break;
        }
    }
    p.what = format!("{what}: close");
    p.both(|s| unsafe { (s.close)(of(s)) });
}

#[test]
fn file_system() {
    let mut r = Rng(1);
    let mut stats = [0u32; 8];
    for round in 0..250 {
        let mut p = Pair::new("files");
        fill(&p, &mut r);
        fill_downloads(&p, &mut r);
        // without a user's directory the C looks at the root of the disk, which may change
        let user = !r.one_in(5);
        let game2 = r.pick(&[None, None, Some(c""), Some(c"mod3")]);
        p.set(&mut r, None);
        p.what = format!("round {round}: init");
        let own = r.one_in(4);
        if own {
            p.write("engine.bin", &zip(&content(&mut r, true)));
        }
        p.both(|s| unsafe {
            let (base, user) = (s.path("base/"), if user { s.path("user/") } else { c"".to_owned() });
            (s.init)(base.as_ptr(), user.as_ptr(), c"data".as_ptr(), game2.map_or(null(), |g| g.as_ptr()));
            if own {
                (s.self_pack)(s.path("engine.bin").as_ptr());
            }
        });
        for step in 0..120 {
            if step > 0 && r.one_in(10) {
                let parm = r.pick(&[None, None, None, None, Some(c"-readonly"), Some(c"-condebug")]);
                p.set(&mut r, parm);
            }
            let name = random_name(&mut r);
            let (f1, f2) = (r.one_in(2), r.one_in(2));
            let mut op = if step == 0 { 0 } else { r.n(26) };
            if matches!(op, 5..=8 | 19) && is_directory(&p, &name) {
                op = 18;
            }
            p.what = format!("round {round} step {step} op {op} {name:?} {f1} {f2}");
            unsafe {
                match op {
                    0 => {
                        let mut n = if r.one_in(10) { 25 } else { r.n(5) };
                        if step == 0 {
                            n = 2;
                        }
                        let dirs: Vec<CString> = (0..n)
                            .map(|i| if n == 25 && r.one_in(2) { c(format!("n{i}").as_bytes()) } else if r.one_in(14) { random_name(&mut r) } else { c(r.pick(GAMES).as_bytes()) })
                            .collect();
                        let dirs: Vec<Str> = dirs.iter().map(|d| d.as_ptr()).collect();
                        let result = p.both(|s| {
                            let x = (s.set_game_dirs)(n as c_int, dirs.as_ptr(), f1, f2);
                            (x, (0..17).map(|i| text((s.game_dirs)(i))).collect::<Vec<_>>())
                        });
                        stats[0] += (result.0 == 1) as u32;
                        p.both(|s| {
                            (s.rescan)();
                            s.neutral(text((s.game_dir)()).unwrap())
                        });
                        p.both(|s| (0..20).map(|i| (text((s.all_game_dirs)(i, 0)), text((s.all_game_dirs)(i, 1)))).collect::<Vec<_>>());
                    }
                    1 | 2 => {
                        let name = if r.one_in(4) { name } else if r.one_in(2) { c(r.pick(DOWNLOADS).as_bytes()) } else { c(format!("{}{}", r.pick(&["pak0", "Pak1", "zz", "b", "dl"]), r.pick(&[".pk3", ".PK3", ".pak", ".dpk", ".obb", ".pk3dir", ".dpkdir", ".zip"])).as_bytes()) };
                        let already = !r.one_in(5);
                        let x = p.both(|s| {
                            let mut a = true;
                            ((s.add_pack)(name.as_ptr(), if already { &mut a } else { null_mut() }, f1, f2), a)
                        });
                        stats[1] += (x == (true, false)) as u32;
                    }
                    3 => p.both(|s| (s.unload_dlcache)()),
                    4 => {
                        let x = p.both(|s| {
                            let d = (s.check_game_dir)(name.as_ptr());
                            ((s.missing)(d), text(d))
                        });
                        let _ = x;
                        p.both(|s| (s.check_game_dir)(r_game(step)).is_null());
                    }
                    5..=8 => {
                        let x = p.both(|s| {
                            let mut size = -7;
                            let d = (s.load)(name.as_ptr(), null_mut(), f1, &mut size);
                            let data = (!d.is_null()).then(|| std::slice::from_raw_parts(d, size as usize + 1).to_vec());
                            if !d.is_null() {
                                (s.free)(d as _);
                            }
                            (size, data)
                        });
                        stats[2] += x.1.is_some() as u32;
                        stats[3] += (coreref_Core_hang != 0) as u32;
                    }
                    9 => {
                        // (a directory is 2^63 bytes long, and the engine ends itself)
                        let which = r.pick(&["base/data/a.txt", "base/Mod1/only.cfg", "nowhere/x", "base/data/pak0.pk3"]);
                        p.both(|s| {
                            let mut size = -7;
                            let d = (s.sys_load)(s.path(which).as_ptr(), null_mut(), f1, if f2 { &mut size } else { null_mut() });
                            let data = (!d.is_null() && f2).then(|| std::slice::from_raw_parts(d, size as usize + 1).to_vec());
                            if !d.is_null() {
                                (s.free)(d as _);
                            }
                            (size, data)
                        });
                    }
                    10..=12 => {
                        let mut files = [null_mut(); 2];
                        let cell = std::cell::RefCell::new(&mut files);
                        let opened = p.both(|s| {
                            let f = (s.open_virtual)(name.as_ptr(), f1);
                            cell.borrow_mut()[(s.letter - b'A') as usize] = f;
                            !f.is_null() && { (*f).flags & 2 == 0 || (*(*f).ztk).comp_length > 0 }
                        });
                        if !files[0].is_null() {
                            stats[4] += opened as u32;
                            // (writing to an archive's file fails, but moves its position)
                            exercise(&mut p, &mut r, files, 12);
                        }
                    }
                    13..=16 => {
                        let mode = r.pick(&[c"wb", c"w", c"a", c"r", c"rb", c"r+", c"a+b", c"w+", c"wbl", c"q", c"", c"rz"]);
                        let mut files = [null_mut(); 2];
                        let cell = std::cell::RefCell::new(&mut files);
                        p.what += &format!(" {mode:?}");
                        let opened = p.both(|s| {
                            let f = (s.open_real)(name.as_ptr(), mode.as_ptr(), f1);
                            cell.borrow_mut()[(s.letter - b'A') as usize] = f;
                            (!f.is_null()).then(|| s.neutral(text((*f).filename).unwrap()))
                        });
                        if opened.is_some() {
                            stats[5] += 1;
                            if f2 && r.one_in(2) {
                                p.both(|s| (s.remove_on_close)(files[(s.letter - b'A') as usize]));
                            }
                            exercise(&mut p, &mut r, files, 12);
                        }
                    }
                    17 => {
                        let blocks: Vec<Vec<u8>> = (0..r.n(4)).map(|_| 0).map(|_| r.pick(&[0, 1, 500, 5000])).collect::<Vec<_>>().into_iter().map(|n| r.data(n)).collect();
                        let (ptrs, sizes): (Vec<_>, Vec<_>) = blocks.iter().map(|b| (b.as_ptr(), b.len() as i64)).unzip();
                        p.both(|s| (s.write_blocks)(name.as_ptr(), ptrs.as_ptr(), sizes.as_ptr(), blocks.len()));
                    }
                    18 => {
                        p.both(|s| ((s.file_type)(name.as_ptr()), text((s.exists)(name.as_ptr())), text((s.which_pack)(name.as_ptr()))));
                    }
                    19 => {
                        let x = p.both(|s| {
                            let mut size = 99;
                            ((s.crc)(name.as_ptr(), &mut size), size, (s.crc)(if f1 { null() } else { name.as_ptr() }, null_mut()))
                        });
                        stats[6] += (x.0 != -1) as u32;
                    }
                    20 => {
                        p.both(|s| {
                            let mut b = name.as_bytes_with_nul().to_vec();
                            (s.sanitize)(b.as_mut_ptr() as _);
                            (b, (s.nasty)(name.as_ptr(), f1))
                        });
                    }
                    21 if !name.is_empty() => {
                        p.both(|s| {
                            let mut b = s.path("made/").into_bytes();
                            b.extend(name.as_bytes().iter().filter(|&&c| c != b'.'));
                            b.push(0);
                            (s.create_path)(b.as_mut_ptr() as _);
                            s.neutral(b)
                        });
                    }
                    _ => {
                        // the console commands
                        let which = r.n(6);
                        let word = r.pick(&["*", "maps/*", "gfx/*/*", "*.txt", "no*", "../*", "mod2", "Mod1", "data"]);
                        let args: Vec<CString> = std::iter::once(c"cmd".to_owned())
                            .chain((0..r.pick(&[0, 1, 1, 1, 2, 3, 20])).map(|_| if r.one_in(2) { random_name(&mut r) } else { c(word.as_bytes()) })
                            // (of patterns over 4095 bytes the C says that it cuts them, then reads behind them)
                            .map(|a| c(&a.as_bytes()[..a.as_bytes().len().min(4000)])))
                            .collect();
                        let argv: Vec<Str> = args.iter().map(|a| a.as_ptr()).collect();
                        p.what += &format!(" command {which} {args:?}");
                        p.both(|s| (s.command)(which as c_int, argv.len() as c_int, argv.as_ptr()));
                    }
                }
                p.what += " then path";
                if op <= 3 {
                    p.both(|s| (s.command)(0, 1, &c"path".as_ptr()));
                }
            }
        }
        p.same_files();
        p.what = format!("round {round}: end");
        p.both(|s| unsafe { (s.shutdown)() });
        assert_eq!(p.totals.get()[1], 0, "round {round}: the port leaves memory");
    }
    println!("{stats:?}");
    assert!(stats[..7].iter().enumerate().all(|(i, &n)| n > if i == 3 { 0 } else { 200 }), "{stats:?}");
}

/// A directory can be opened, but says it has 2^63 bytes: loading it ends the engine, with and without the port.
fn is_directory(p: &Pair, name: &CStr) -> bool {
    let found = p.sides.iter().map(|s| unsafe {
        let f = (s.open_virtual)(name.as_ptr(), true);
        let large = !f.is_null() && (s.size)(f) > 1 << 40;
        if !f.is_null() {
            (s.close)(f);
        }
        large
    });
    let found = found.fold(false, |a, b| a | b);
    log();
    found
}

/// a game directory that exists more often than those of random_name
fn r_game(step: usize) -> Str {
    [c"data", c"mod2", c"Mod1", c"../data", c"nothing"][step % 5].as_ptr()
}

#[test]
fn deflating() {
    let mut p = Pair::new("deflate");
    let mut r = Rng(2);
    let mut good = 0;
    for round in 0..3000 {
        let n = r.pick(&[0, 1, 40, 2047, 2048, 2049, 4096, 9000, 60000]);
        let n = if r.one_in(2) { n } else { r.n(n + 1) };
        let data = r.data(n);
        let level = r.n(13) as c_int - 2;
        p.what = format!("round {round}: {n} level {level}");
        let packed = p.both(|s| unsafe {
            let mut size = 1;
            let d = (s.deflate)(data.as_ptr(), n, &mut size, level, null_mut());
            let v = (!d.is_null()).then(|| std::slice::from_raw_parts(d, size).to_vec());
            if !d.is_null() {
                (s.free)(d as _);
            }
            (size, v)
        });
        let mut packed = packed.1.unwrap_or_else(|| deflate(&data));
        match r.n(4) {
            0 => {
                for _ in 0..1 + r.n(3) {
                    let i = r.n(packed.len());
                    packed[i] = r.u() as u8;
                }
            }
            1 => packed.truncate(r.n(packed.len() + 1)),
            _ => {}
        }
        let x = p.both(|s| unsafe {
            let mut size = 1;
            let d = (s.inflate)(packed.as_ptr(), packed.len(), &mut size, null_mut());
            let v = (!d.is_null()).then(|| std::slice::from_raw_parts(d, size).to_vec());
            if !d.is_null() {
                (s.free)(d as _);
            }
            (size, v)
        });
        good += (x.1.as_ref() == Some(&data)) as u32;
    }
    assert!(good > 1000);
}

// ---- wad files

fn wad(id: &[u8], lumps: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.resize(12, 0);
    let mut table = Vec::new();
    for (name, data) in lumps {
        table.extend((out.len() as u32).to_le_bytes());
        table.extend((data.len() as u32).to_le_bytes());
        table.extend((data.len() as u32).to_le_bytes());
        table.extend([0x43, 0, 0, 0]);
        let mut n = name.clone();
        n.resize(16, 0);
        table.extend(n);
        out.extend(data);
    }
    let at = out.len() as u32;
    out[4..8].copy_from_slice(&(lumps.len() as u32).to_le_bytes());
    out[8..12].copy_from_slice(&at.to_le_bytes());
    out.extend(table);
    out
}
/// a texture of Half-Life
fn miptex(r: &mut Rng, name: &[u8]) -> Vec<u8> {
    let (w, h) = (r.pick(&[0, 1, 7, 16, 17, 64, 128]), r.pick(&[1, 8, 16, 33, 64]));
    let mut out = name.to_vec();
    out.resize(16, 0);
    let mut at = 40;
    out.extend((w as u32).to_le_bytes());
    out.extend((h as u32).to_le_bytes());
    for i in 0..4 {
        out.extend((at as u32).to_le_bytes());
        at += (w >> i) * h >> i;
    }
    let size = (at + 2 + 768).max(40);
    out.extend((40..size).map(|_| if r.one_in(5) { 255 } else { r.u() as u8 }));
    out
}
fn damage(r: &mut Rng, data: &mut Vec<u8>) {
    match r.n(5) {
        0 => {
            for _ in 0..r.pick(&[1, 4]) {
                let i = r.n(data.len());
                data[i] = r.pick(&[0, 1, 0x7f, 0x80, 0xff, 0x20]);
            }
        }
        1 => {
            // the numbers of the header and the table (which is at the end)
            let i = if r.one_in(3) { 4 + r.n(8) } else { data.len().saturating_sub(1 + r.n(400)) };
            if let Some(b) = data.get_mut(i) {
                *b = r.pick(&[0, 1, 3, 0x7f, 0x80, 0xff]);
            }
        }
        2 if r.one_in(3) => data.truncate(r.n(data.len() + 1)),
        _ => {}
    }
}

#[test]
fn wads() {
    const NAMES: &[&[u8]] = &[b"conchars", b"CONCHARS", b"{Fence", b"{fence", b"exactly16letters", b"EXACTLY16letters", b"exactly16letterz", b"a", b"", b"sky", b"x\xc4\xe4", b"@[`{Z"];
    let mut r = Rng(4);
    let mut stats = [0u32; 3];
    for round in 0..1500 {
        let mut p = Pair::new("wads");
        // the C keeps its buffer if a texture is damaged
        p.memory = false;
        p.write("base/data/x.txt", b"x");
        if !r.one_in(6) {
            let id: &[u8] = if r.one_in(9) { b"WAD3" } else { b"WAD2" };
            let lumps: Vec<_> = (0..r.n(9)).map(|_| (r.pick(NAMES).to_vec(), { let n = r.n(300); r.data(n) })).collect();
            let mut data = wad(id, &lumps);
            damage(&mut r, &mut data);
            p.write("base/data/gfx.wad", &data);
        }
        for i in 0..3 {
            let id: &[u8] = if r.one_in(15) { b"WAD2" } else { b"WAD3" };
            let lumps: Vec<_> = (0..r.n(9))
                .map(|_| {
                    let name = r.pick(NAMES);
                    (name.to_vec(), miptex(&mut r, name))
                })
                .collect();
            let mut data = wad(id, &lumps);
            damage(&mut r, &mut data);
            p.write(&format!("base/data/t{i}.wad"), &data);
        }
        p.what = format!("round {round}");
        p.both(|s| unsafe {
            (s.init)(s.path("base/").as_ptr(), c"".as_ptr(), c"data".as_ptr(), null());
            (s.set)(0, 0, 0, 0, 1, 78, null());
            (s.set_game_dirs)(0, null(), false, false);
            (s.rescan)();
            (s.image_size)(&mut 5, &mut 6, true);
        });
        for step in 0..40 {
            let name = c(r.pick(NAMES));
            let longer = c(&[name.as_bytes(), b"longer than sixteen"].concat());
            let name = if r.one_in(8) { longer } else { name };
            let op = r.n(12);
            p.what = format!("round {round} step {step} op {op} {name:?}");
            let picture = |s: &Side, d: *mut u8| unsafe {
                let (mut w, mut h) = (0, 0);
                (s.image_size)(&mut w, &mut h, false);
                let v = (!d.is_null()).then(|| std::slice::from_raw_parts(d, (w * h * 4) as usize).to_vec());
                if !d.is_null() {
                    (s.free)(d as _);
                }
                (w, h, v)
            };
            unsafe {
                match op {
                    0 if r.one_in(3) => p.both(|s| (s.wad_unload)()),
                    0 | 1 => {
                        let file = c(r.pick(&["t0.wad", "t1.wad", "t2.wad", "gfx.wad", "no.wad", "x.txt"]).as_bytes());
                        let complain = r.n(2) as c_int;
                        p.both(|s| (s.wad_load)(file.as_ptr() as _, complain));
                    }
                    2 => {
                        let n = r.pick(NAMES);
                        let mut data = miptex(&mut r, n);
                        if r.one_in(3) {
                            let i = r.n(data.len().min(44));
                            data[i] = r.u() as u8;
                        } else if r.one_in(3) {
                            let less = if r.one_in(2) { r.n(3) } else { r.n(data.len() + 1) };
                            data.truncate(data.len() - less.min(data.len()));
                        }
                        let x = p.both(|s| picture(s, (s.convert_wad3)(data.as_ptr() as _, data.len() as c_int)));
                        stats[0] += x.2.is_some() as u32;
                    }
                    3..=6 => {
                        let x = p.both(|s| {
                            let mut size = -7;
                            let d = (s.wad_lump)(name.as_ptr(), &mut size);
                            (size, (!d.is_null()).then(|| std::slice::from_raw_parts(d, size as usize).to_vec()))
                        });
                        stats[1] += x.1.is_some() as u32;
                    }
                    _ => {
                        let x = p.both(|s| picture(s, (s.wad_texture)(name.as_ptr() as _)));
                        stats[2] += x.2.is_some() as u32;
                    }
                }
            }
        }
        p.what = format!("round {round}: end");
        p.both(|s| unsafe { (s.shutdown)() });
        assert_eq!(p.totals.get()[1], 0, "round {round}: the port leaves memory");
    }
    println!("{stats:?}");
    assert!(stats.iter().all(|&n| n > 1000), "{stats:?}");
}

#[test]
fn windows_names() {
    let mut r = Rng(5);
    let mut valid = 0;
    for round in 0..300000 {
        let n = r.n(12);
        let wide: Vec<u16> = (0..n).map(|_| match r.n(5) { 0 => r.u() as u16, 1 => r.pick(&[0x7f, 0x80, 0x7ff, 0x800, 0xd800, 0xdfff, 0xffff]), _ => r.u() as u16 & 0x7f }).collect();
        let max = r.n(40);
        let narrow = [coreref_towtf8, xrs::wtf8::xrs_towtf8].map(|f: unsafe extern "C" fn(_, _, _, _) -> _| unsafe {
            let mut b = vec![0x55 as c_char; max + 2];
            (f(wide.as_ptr(), n as c_int, b.as_mut_ptr(), max as c_int), b)
        });
        assert_eq!(narrow[0], narrow[1], "round {round} {wide:x?} {max}");
        let mut text: Vec<u8> = narrow[0].1[..narrow[0].0 as usize].iter().map(|&c| c as u8).collect();
        if r.one_in(2) && !text.is_empty() {
            let i = r.n(text.len());
            text[i] = r.u() as u8;
        }
        let text = CString::new(text.split(|&c| c == 0).next().unwrap()).unwrap();
        let len = text.as_bytes().len();
        let max = if r.one_in(3) { r.n(12) } else { len };
        let [(a, a_out), (b, b_out)] = [coreref_fromwtf8, xrs::wtf8::xrs_fromwtf8].map(|f: unsafe extern "C" fn(_, _, _, _) -> _| unsafe {
            let mut b = vec![0x5555u16; max + 2];
            (f(text.as_ptr(), len as c_int, b.as_mut_ptr(), max as c_int), b)
        });
        assert_eq!(a, b, "round {round} {text:?} {max}");
        if a >= 0 {
            assert_eq!(a_out, b_out, "round {round} {text:?} {max}");
            valid += 1;
        } else {
            // the port also terminates it
            let end = b_out.iter().position(|&c| c == 0).unwrap();
            assert_eq!(a_out[..end], b_out[..end]);
            assert!(a_out[end..] == b_out[end..] || a_out[end] == 0x5555);
        }
    }
    assert!(valid > 100000, "{valid}");
}

// ---- speed: cargo test ... --test core_diff -- --ignored --nocapture bench

/// the best time of `f` for each side in microseconds, taking turns
fn race(p: &Pair, rounds: usize, f: impl Fn(&Side)) -> [f64; 2] {
    let mut best = [f64::MAX; 2];
    for _ in 0..rounds {
        for (s, best) in p.sides.iter().zip(&mut best) {
            let t = Instant::now();
            f(s);
            *best = best.min(t.elapsed().as_secs_f64() * 1e6);
        }
    }
    best
}
fn report(what: &str, [c, rust]: [f64; 2]) {
    println!("{what:<46} C {c:>9.1} us   Rust {rust:>9.1} us   {:.2}x", c / rust);
}

#[test]
#[ignore]
fn bench() {
    let p = Pair::new("bench");
    let mut r = Rng(3);
    let mut files: Vec<ZipFile> = (0..3000).map(|i| file(format!("textures/set{}/tex_{i}.tga", i % 40).as_bytes(), &r.data(200))).collect();
    for (name, n) in [("small", 1500), ("middle", 60000), ("large", 2000000)] {
        for deflated in [false, true] {
            // text-like, compresses about 3:1
            let data: Vec<u8> = (0..n).map(|i| b"the quick brown fox "[(i * 7 / 5 + r.n(3)) % 20]).collect();
            let mut f = file(format!("{name}{}", deflated as u8).as_bytes(), &data);
            f.deflated = deflated;
            files.push(f);
        }
    }
    p.write("base/data/pak0.pk3", &zip(&files));
    p.write("base/data/plain.txt", &r.data(3000));
    unsafe {
        for s in &p.sides {
            (s.init)(s.path("base/").as_ptr(), s.path("user/").as_ptr(), c"data".as_ptr(), null());
            (s.set)(0, 0, 0, 0, 1, 78, null());
            (s.set_game_dirs)(0, null(), false, false);
            (s.rescan)();
        }
        log();
        report("rescan", race(&p, 30, |s| { (s.rescan)(); log(); }));
        for name in [c"small0", c"small1", c"middle0", c"middle1", c"large0", c"large1", c"plain.txt", c"nowhere"] {
            report(&format!("100 x FS_LoadFile {name:?}"), race(&p, 20, |s| {
                for _ in 0..100 {
                    let d = (s.load)(name.as_ptr(), null_mut(), true, null_mut());
                    if !d.is_null() {
                        (s.free)(d as _);
                    }
                }
            }));
        }
        for n in [2000, 100000, 2000000] {
            let data: Vec<u8> = (0..n).map(|i| b"the quick brown fox "[(i * 7 / 5 + r.n(3)) % 20]).collect();
            let packed = deflate(&data);
            report(&format!("FS_Inflate to {n}"), race(&p, 20, |s| {
                let d = (s.inflate)(packed.as_ptr(), packed.len(), &mut 0, null_mut());
                (s.free)(d as _);
            }));
        }
        let name = |i: usize| format!("{}tex_{i}", b"{~-+"[i % 4] as char).into_bytes();
        let lumps: Vec<_> = (0..3000).map(|i| (name(i), miptex(&mut r, &name(i)))).collect();
        p.write("base/data/hl.wad", &wad(b"WAD3", &lumps));
        report("load a wad of 3000 textures", race(&p, 20, |s| {
            (s.wad_unload)();
            (s.wad_load)(c"hl.wad".as_ptr() as _, 1);
        }));
        report("100 x W_GetTextureBGRA", race(&p, 20, |s| {
            for i in 0..100 {
                let d = (s.wad_texture)(c(&name(i * 29)).as_ptr() as _);
                if !d.is_null() {
                    (s.free)(d as _);
                }
            }
        }));
        for s in &p.sides {
            (s.shutdown)();
        }
    }
}
