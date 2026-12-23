// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! q3shader/*.rs behind the engine's own C (R_q3_*) against the original functions of model_shared.c (C_q3_*):
//! every shader_t and texture_t byte for byte, the console output with the calls into the engine (in order), the
//! last token, and the files written. Scripts are made up (every keyword, soup, broken text) or the installed ones.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_double, c_int, c_long, c_uint, c_void, CStr, CString};
use std::mem::{offset_of, size_of, zeroed, MaybeUninit};
use std::os::unix::fs::FileExt;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use xrs::q3shader::number::{parse_double, push_float, push_int, push_int3};
use xrs::q3shader::skinfile::SkinFile;
use xrs::q3shader::table::{count, Table};
use xrs::q3shader::types::{Layer, Shader};
use xrs::sys::{aliasbone_t, animscene_t, blendweights_s, model_t, msurface_t, texture_shaderpass_t, texture_t};

#[repr(C)]
struct File {
    name: *const c_char,
    text: *const c_char,
    size: usize,
}
type LoadTexture = unsafe extern "C" fn(*mut c_void, *const c_char, *mut texture_t, *const c_char, bool, bool, c_int, c_int) -> bool;
type Cb = unsafe extern "C" fn(c_uint, c_int, c_int, f32, bool, *const c_char, *mut c_void);

macro_rules! sides {
    ($(fn $c:ident $r:ident ($($a:ident: $t:ty),*) $(-> $ret:ty)?;)*) => {
        extern "C" { $(fn $c($($a: $t),*) $(-> $ret)?; fn $r($($a: $t),*) $(-> $ret)?;)* }
    };
}
sides! {
    fn C_q3_Mod_LoadQ3Shaders R_q3_Mod_LoadQ3Shaders();
    fn C_q3_Mod_LookupQ3Shader R_q3_Mod_LookupQ3Shader(name: *const c_char) -> *mut Shader;
    fn C_q3_Mod_LoadTextureFromQ3Shader R_q3_Mod_LoadTextureFromQ3Shader(pool: *mut c_void, modelname: *const c_char, t: *mut texture_t, name: *const c_char, warn: bool, fallback: bool, tf: c_int, mf: c_int) -> bool;
    fn C_q3_Mod_LoadSkinFiles R_q3_Mod_LoadSkinFiles() -> *mut SkinFile;
    fn C_q3_parsegroups R_q3_parsegroups(buf: *const c_char, cb: Option<Cb>, pass: *mut c_void) -> c_int;
    fn C_q3_framegroupify R_q3_framegroupify(m: *mut model_t, buf: *const c_char);
    fn C_q3_obj R_q3_obj(m: *mut model_t, a: *const c_char, b: *const c_char, c: *const c_char);
    fn C_q3_freeother R_q3_freeother();
    fn C_q3_smd R_q3_smd(m: *mut model_t, a: *const c_char, first: c_int, num: c_int, tris: bool);
}
extern "C" {
    static mut q3t_files: *mut File;
    static mut q3t_numfiles: c_int;
    static mut q3t_quiet: c_int;
    static mut q3t_written: *mut u8;
    static mut q3t_numwritten: usize;
    static mut C_com_token: [c_char; 16384];
    static mut C_com_token_len: c_uint;
    static mut R_q3_com_token: [c_char; 16384];
    static mut R_q3_com_token_len: c_uint;
    fn C_q3_shaders(out: *mut *mut Shader, max: c_int) -> c_int;
    fn R_q3_table() -> *mut Table;
    fn q3t_setcvar(i: c_int, v: f32);
    fn q3t_setup(m: *mut model_t, dedicated: bool);
    fn q3t_inflate(i: *const u8, n: usize, o: *mut u8, max: usize) -> c_long;
    fn xrs_test_log_take(out: *mut u8, max: usize) -> usize;
    fn snprintf(b: *mut c_char, n: usize, f: *const c_char, ...) -> c_int;
    fn atof(s: *const c_char) -> c_double;
    fn mallopt(p: c_int, v: c_int) -> c_int;
}

/// the fakes have globals: one test at a time
fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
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
}

/// the console output, without the source line in dp_strlcpy's warning
fn log() -> String {
    let mut b = vec![0u8; 65536];
    let n = unsafe { xrs_test_log_take(b.as_mut_ptr(), b.len()) };
    // the renamed functions print their names
    let s = String::from_utf8_lossy(&b[..n]).replace("C_q3_", "").replace("R_q3_", "");
    let mut out = String::new();
    let mut parts = s.split(": src string unterminated");
    let mut prev = parts.next().unwrap();
    for p in parts {
        out += prev.trim_end_matches(|c: char| c.is_ascii_digit());
        out += "N: src string unterminated";
        prev = p;
    }
    out + prev
}
fn same_log(what: &str, cl: &str) {
    let rl = log();
    if cl != rl {
        let i = cl.lines().zip(rl.lines()).position(|(a, b)| a != b).unwrap_or(cl.lines().count().min(rl.lines().count()));
        panic!("{what}: line {i}\nC printed    {:?}\nRust printed {:?}", cl.lines().nth(i), rl.lines().nth(i));
    }
}
unsafe fn same_token(what: &str) {
    let (c, r) = (CStr::from_ptr(&raw const C_com_token as *const c_char), CStr::from_ptr(&raw const R_q3_com_token as *const c_char));
    assert!(c == r && C_com_token_len == R_q3_com_token_len, "{what}: last token {c:?} {r:?}");
}

fn c(s: &[u8]) -> CString {
    CString::new(s).unwrap()
}

/// makes these the files of the fake file system while `f` runs
unsafe fn with_files(files: &[(&str, &[u8])], f: impl FnOnce()) {
    let names: Vec<CString> = files.iter().map(|f| c(f.0.as_bytes())).collect();
    let mut v: Vec<File> = files.iter().zip(&names).map(|(f, n)| File { name: n.as_ptr(), text: f.1.as_ptr() as *const c_char, size: f.1.len() }).collect();
    q3t_files = v.as_mut_ptr();
    q3t_numfiles = v.len() as c_int;
    f();
    q3t_numfiles = 0;
}

fn bytes<T>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v as *const T as *const u8, size_of::<T>()) }
}

/// a shader's bytes with the texture name pointers cleared, and the names
unsafe fn contents(s: *const Shader) -> (Vec<u8>, Vec<CString>) {
    let mut b = bytes(&*s).to_vec();
    let mut names = vec![];
    for i in 0..8 {
        let l = &(*s).layers[i];
        let at = offset_of!(Shader, layers) + i * size_of::<Layer>() + offset_of!(Layer, texturename);
        b[at..at + 8].fill(!l.texturename.is_null() as u8);
        if !l.texturename.is_null() {
            names.extend((0..l.numframes as usize).map(|k| CStr::from_ptr(*l.texturename.add(k)).to_owned()));
        }
    }
    (b, names)
}

/// Loads the scripts on both sides and compares everything. Returns the shaders' names.
unsafe fn load(what: &str, files: &[(&str, &[u8])]) -> Vec<CString> {
    with_files(files, || {
        log();
        C_q3_Mod_LoadQ3Shaders();
        let cl = log();
        R_q3_Mod_LoadQ3Shaders();
        same_log(what, &cl);
    });
    if !files.is_empty() {
        same_token(what);
    }
    let mut all = vec![null_mut(); 100000];
    let n = C_q3_shaders(all.as_mut_ptr(), all.len() as c_int) as usize;
    assert_eq!(n, count(R_q3_table()), "{what}: number of shaders");
    let mut names = vec![];
    for &s in &all[..n] {
        let name = CStr::from_ptr((*s).name.as_ptr()).to_owned();
        lookup(what, &name);
        names.push(name);
    }
    lookup(what, c"");
    lookup(what, c"no such shader");
    names
}
unsafe fn lookup(what: &str, name: &CStr) {
    let (a, b) = (C_q3_Mod_LookupQ3Shader(name.as_ptr()), R_q3_Mod_LookupQ3Shader(name.as_ptr()));
    assert_eq!(a.is_null(), b.is_null(), "{what}: {name:?} found");
    if !a.is_null() {
        let (a, b) = (contents(a), contents(b));
        assert_eq!(a.1, b.1, "{what}: {name:?} textures");
        if let Some(i) = a.0.iter().zip(&b.0).position(|(a, b)| a != b) {
            panic!("{what}: {name:?} differs at byte {i}: {} {}", a.0[i], b.0[i]);
        }
    }
}

const KEYWORDS: &str = "surfaceparm dpshadow dpnoshadow dpnortlight dpreflectcube dpmeshcollisions dpshaderkillifcvarzero dpnoshaderkillifcvarzero
 dpshaderkillifcvar dpnoshaderkillifcvar sky skyparms cull nomipmaps nopicmip polygonoffset dppolygonoffset dptransparentsort dprefract
 dpreflect dpcamera dpwater dpwaterscroll dpglossintensitymod dpglossexponentmod dprtlightambient dpoffsetmapping deformvertexes
 dp_water dp_reflect DP_offsetmapping dp_reflectcube qer_editorimage q3map_surfacelight dp_";
const LAYERKEYWORDS: &str = "blendfunc alphafunc map clampmap animmap animclampmap rgbgen alphagen texgen tcgen tcmod depthwrite dp_map";
/// second words by first word
const VALUES: &[(&str, &str)] = &[
    ("surfaceparm", "alphashadow areaportal botclip clusterportal detail donotenter dust hint fog lava lightfilter lightgrid metalsteps nodamage nodlight nodraw nodrop noimpact nolightmap nomarks nomipmaps nonsolid origin playerclip sky slick slime structural trans water pointlight antiportal skip custom1 CUSTOM2 custom3 bogus"),
    ("dpshaderkillifcvarzero", "v0 v1"),
    ("dpnoshaderkillifcvarzero", "v0 v1"),
    ("dpshaderkillifcvar", "v0 v1 v0.5"),
    ("dpnoshaderkillifcvar", "v0 v1 v0.5"),
    ("sky", "env/sky1 env/a"),
    ("skyparms", "- 0 1 env/sky2 12abc"),
    ("cull", "disable none twosided front"),
    ("dptransparentsort", "sky distance hud bogus"),
    ("dpoffsetmapping", "disable none off default normal linear relief - bogus"),
    ("deformvertexes", "projectionshadow autosprite autosprite2 text0 text1 text2 text3 text4 text5 text6 text7 bulge normal wave move bogus"),
    ("blendfunc", "add addalpha filter blend bogus"),
    ("alphafunc", "GE128 GT0"),
    ("map", "$lightmap textures/a textures/b.tga $whiteimage"),
    ("clampmap", "$LightMap textures/c"),
    ("animmap", "1 0.5"),
    ("rgbgen", "identity const entity exactvertex identitylighting lightingdiffuse oneminusentity oneminusvertex vertex wave bogus"),
    ("alphagen", "identity const entity lightingspecular oneminusentity oneminusvertex portal vertex vertex wave bogus"),
    ("tcgen", "base texture environment lightmap vector bogus"),
    ("texgen", "base texture environment lightmap vector bogus"),
    ("tcmod", "entitytranslate rotate scale scroll page stretch transform turb bogus"),
];
const BLENDS: &str = "GL_ONE GL_ZERO GL_SRC_COLOR GL_SRC_ALPHA GL_DST_COLOR GL_DST_ALPHA GL_ONE_MINUS_SRC_COLOR GL_ONE_MINUS_SRC_ALPHA GL_ONE_MINUS_DST_COLOR GL_ONE_MINUS_DST_ALPHA GL_BOGUS";
const WAVES: &str = "sin square triangle sawtooth inversesawtooth noise none user1sin user9square userxnoise user user3 USER12triangle user\u{e9}sin bogus";
const NUMBERS: &str = "0 1 -1 0.5 .25 -0.0 3. 1e3 -2.5e-2 0x10 1.17549435e-38 16777217 0.1 99999999999999999999 123456789.123456789 nan inf -inf junk 1.5x +2 - . 255 65535 1e400 0.30000001192092896 9007199254740993";
const ODD: &str = "\"quoted text\" 'single' \"\\n\" \"}\" \"{\" , ( ) [ ] : ; \"\" \"a\\tb\" /*c*/ == != < > <= >= bias match match8 match16 averyveryverylongwordaveryveryverylongwordaveryveryverylongwordaveryveryverylongword";

fn word<'a>(r: &mut Rng, list: &'a str) -> &'a str {
    let v: Vec<&str> = if list == ODD { list.split(' ').collect() } else { list.split_whitespace().collect() };
    r.pick(&v)
}
fn cased(r: &mut Rng, s: &str) -> String {
    match r.n(4) {
        0 => s.to_uppercase(),
        1 => s.chars().map(|c| if r.one_in(2) { c.to_ascii_uppercase() } else { c }).collect(),
        _ => s.to_string(),
    }
}
/// a line of a shader or layer, mostly sensible
fn line(r: &mut Rng, keywords: &str, out: &mut String) {
    let key = word(r, keywords);
    *out += &cased(r, key);
    let plain = key.to_lowercase();
    let mut parms = r.pick(&[0usize, 1, 1, 2, 3, 4, 5, 6, 8, 11, 12]);
    if r.one_in(60) {
        parms = 60 + r.n(12);
    }
    for i in 0..parms {
        out.push_str(r.pick(&[" ", " ", "\t", "  "]));
        let v = VALUES.iter().find(|v| v.0 == plain).filter(|_| i == 0 && !r.one_in(12));
        let w = if let Some(v) = v {
            word(r, v.1)
        } else if plain == "blendfunc" && parms == 2 {
            word(r, BLENDS)
        } else if plain.contains("ifcvar") && i == 1 {
            word(r, "== != > < >= <= =")
        } else {
            match r.n(14) {
                0..=8 => word(r, NUMBERS),
                9..=11 => word(r, WAVES),
                12 => word(r, "bias match match8 match16"),
                _ => word(r, ODD),
            }
        };
        *out += &cased(r, w);
    }
    if r.one_in(12) {
        *out += " // comment";
    }
    // some lines end in the closing brace
    out.push_str(if r.one_in(25) { " }\n" } else { r.pick(&["\n", "\n", "\r\n", "\n\n\t"]) });
}
fn script(r: &mut Rng, shaders: usize, names: usize) -> String {
    let mut s = String::new();
    for _ in 0..shaders {
        let name = match r.n(40) {
            0 => "\"\"".to_string(),
            1 => "textures/".to_string() + &"long".repeat(20) + &r.n(3).to_string(),
            _ => format!("textures/set/s{}", r.n(names)),
        };
        s += &cased(r, &name);
        s += r.pick(&["\n{\n", " {\n", "\n// c\n{ "]);
        for _ in 0..r.n(12) {
            if r.one_in(3) {
                s += "{\n";
                for _ in 0..r.n(8) {
                    line(r, LAYERKEYWORDS, &mut s);
                }
                s += "}\n";
            } else {
                line(r, KEYWORDS, &mut s);
            }
        }
        s += "}\n";
    }
    s
}
const CUSTOM: &str = "// c\n{\nx 1\n}\n{\ncustom1 0x10000000\nCustom2 32\ncustom3 -1\ncustom1 7\n}\n";

unsafe fn random_cvars(r: &mut Rng) {
    for i in 0..13 {
        q3t_setcvar(i, if i == 0 { r.one_in(8) as u8 as f32 } else { r.pick(&[0.0, 0.0, 1.0, 1.0, 0.5, -2.0, 3.25]) });
    }
}
unsafe fn default_cvars() {
    for (i, v) in [0.0, 0.0, 0.0, 1.0, 1.0, 0.0, -2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0].into_iter().enumerate() {
        q3t_setcvar(i as c_int, v);
    }
}

#[test]
fn every_keyword() {
    let _l = lock();
    unsafe {
        default_cvars();
        // each keyword with each of its values and 0 to 8 numbers
        let mut s = String::new();
        let mut n = 0;
        for (keys, layer) in [(KEYWORDS, false), (LAYERKEYWORDS, true)] {
            for key in keys.split_whitespace() {
                let values = VALUES.iter().find(|v| v.0 == key).map_or("5", |v| v.1);
                for value in values.split(' ') {
                    for parms in 0..14 {
                        let mut l = key.to_string();
                        for i in 0..parms {
                            l += &if i == 0 { format!(" {value}") } else { format!(" {}.{i}", i + 1) };
                        }
                        n += 1;
                        s += &if layer { format!("k{n}\n{{\n{{\n{l}\n}}\n}}\n") } else { format!("k{n}\n{{\n{l}\n}}\n") };
                    }
                }
            }
        }
        for wave in WAVES.split_whitespace() {
            for l in ["rgbgen wave W 1 2 3 4 5", "alphagen wave W 1 2 3 4 5", "tcmod stretch W 1 2 3 4 5"] {
                n += 1;
                s += &format!("k{n}\n{{\n{{\n{}\n}}\n}}\n", l.replace('W', wave));
            }
            for l in ["deformvertexes wave 100 W 1 2 3 4 5", "deformvertexes move 1 2 3 W 4 5 6 7 8"] {
                n += 1;
                s += &format!("k{n}\n{{\n{}\n}}\n", l.replace('W', wave));
            }
        }
        for a in BLENDS.split(' ') {
            for b in BLENDS.split(' ') {
                n += 1;
                s += &format!("k{n}\n{{\n{{\nmap x\nblendfunc {a} {b}\n}}\n}}\n");
            }
        }
        for op in ["==", "!=", "<", ">", "<=", ">=", "="] {
            for (a, b) in [("v1", "1"), ("v1", "2"), ("v2", "1"), ("vnan", "1"), ("v0.1", "0.1"), ("v1", "")] {
                for k in ["dpshaderkillifcvar", "dpnoshaderkillifcvar"] {
                    n += 1;
                    s += &format!("k{n}\n{{\ndpshaderkillifcvarzero v{}\n{k} {a} {op} {b}\n}}\n", n & 1);
                }
            }
        }
        let names = load("keywords", &[("scripts/custinfoparms.txt", CUSTOM.as_bytes()), ("scripts/a.shader", b""), ("scripts/b.shader", s.as_bytes())]);
        assert!(names.len() > 2000, "{}", names.len());
        // the first file ends shaders differently
        load("keywords in the first file", &[("scripts/b.shader", s.as_bytes())]);
    }
}

#[test]
fn random_scripts() {
    let _l = lock();
    let mut r = Rng(11);
    unsafe {
        for round in 0..3000 {
            random_cvars(&mut r);
            let mut files: Vec<Vec<u8>> = (0..1 + r.n(3)).map(|_| {
                let (n, names) = (r.n(6), r.pick(&[1, 3, 40]));
                script(&mut r, n, names).into_bytes()
            }).collect();
            if r.one_in(3) {
                // broken: bytes changed, removed or repeated, the end cut
                for f in &mut files {
                    for _ in 0..r.n(6) {
                        if f.is_empty() {
                            break;
                        }
                        let i = r.n(f.len());
                        match r.n(5) {
                            0 => f[i] = r.pick(b"{}\"'\n\r\\/ *,\x00\xff"),
                            1 => drop(f.remove(i)),
                            2 => f.truncate(i),
                            _ => f.insert(i, r.pick(b"{}{}\"'\n\\/ ")),
                        }
                    }
                }
            }
            let custom: Vec<u8> = match r.n(6) {
                0 => b"{ }".to_vec(),
                1 => b"surface".to_vec(),
                2 => b"{ a } b".to_vec(),
                3 => format!("{{}}{{ {} }}", (0..300).map(|i| format!("c{i} {i} ")).collect::<String>()).into_bytes(),
                4 => CUSTOM.as_bytes()[..r.n(CUSTOM.len())].to_vec(),
                _ => CUSTOM.as_bytes().to_vec(),
            };
            let names = ["scripts/a.shader", "scripts/b.shader", "scripts/c.shader"];
            let mut list: Vec<(&str, &[u8])> = names.iter().zip(&files).map(|(n, f)| (*n, &f[..])).collect();
            if !r.one_in(4) {
                list.push(("scripts/custinfoparms.txt", &custom));
            }
            load(&format!("round {round}"), &list);
        }
        // nothing to load
        load("no scripts", &[]);
    }
}

/// shaders without a name take part in a bucket in a strange way: a name whose bucket is that of ""
#[test]
fn empty_names() {
    let _l = lock();
    unsafe {
        default_cvars();
        let bucket = |s: &[u8]| xrs::msg::crc::crc_block_case_insensitive(s) % 1021;
        let same: Vec<String> = (0..).map(|i| format!("n{i}")).filter(|s| bucket(s.as_bytes()) == bucket(b"")).take(5).collect();
        // the braces on their own lines: only in the first file would one behind a keyword end the shader
        let empty = "\"\"\n{\ncull none\n}\n";
        let named = |i: usize| format!("{} {{ cull none\n nopicmip\n }}\n", same[i]);
        for order in [vec![9], vec![9, 0], vec![0, 9], vec![0, 9, 1], vec![0, 9, 9], vec![0, 9, 1, 9, 2, 9], vec![0, 1, 9, 0, 1], vec![9, 9, 0, 9, 9, 3]] {
            let text: String = order.iter().map(|&i| if i == 9 { empty.to_string() } else { named(i) }).collect();
            let names = load(&format!("{order:?}"), &[("scripts/a.shader", b""), ("scripts/b.shader", text.as_bytes())]);
            // the empty name was stored, and overwritten by the next new shader of the bucket
            let empty = names.iter().filter(|n| n.is_empty()).count();
            assert!(order != [0, 9] || empty == 1, "{names:?}");
            assert!(order != [0, 9, 1] || (empty, names.len()) == (0, 2), "{names:?}");
            for s in &same {
                lookup(&format!("{order:?}"), &c(s.as_bytes()));
            }
        }
    }
}

/// what two runs of the texture loader leave, without addresses: passes as contents
unsafe fn texture_contents(t: *const texture_t) -> (Vec<u8>, Vec<Vec<u8>>, [c_int; 3]) {
    let mut b: texture_t = std::ptr::read(t);
    let passes: Vec<Vec<u8>> = b.shaderpasses.iter().map(|&p| if p.is_null() { vec![] } else { bytes::<texture_shaderpass_t>(&*p).to_vec() }).collect();
    let index = |p: *mut texture_shaderpass_t| if p.is_null() { -1 } else { (*t).shaderpasses.iter().position(|&q| q == p).map_or(-2, |i| i as c_int) };
    let i = [index(b.materialshaderpass), index(b.backgroundshaderpass), (b.currentframe as *const texture_t == t) as c_int];
    b.shaderpasses = [null_mut(); 8];
    b.materialshaderpass = null_mut();
    b.backgroundshaderpass = null_mut();
    b.currentframe = null_mut();
    (bytes(&b).to_vec(), passes, i)
}

/// both sides make a texture of the same garbage
unsafe fn texture(r: &mut Rng, name: Option<&CStr>, model: &mut model_t) {
    let mut start: Box<texture_t> = Box::new(zeroed());
    start.surfaceflags = r.pick(&[0, 0, 0, 128, 4, 132]);
    start.q2contents = r.pick(&[0, 0, 5]);
    start.biaspolygonfactor = 1.5;
    start.supercontents = 77;
    start.endpostshaderpass = 9;
    start.name = [b'z' as c_char; 64];
    let (tf, mf) = (r.pick(&[0, 0x302, 0x4302, 0x8001, 0x103, 0x203]), r.pick(&[0x40, 0x20000040, 0x10040]));
    let (warn, fallback, dedicated, noworld) = (r.one_in(2), r.one_in(2), r.one_in(5), r.one_in(9));
    random_cvars(r);
    let mut run = |f: LoadTexture| {
        let mut t = Box::new(std::ptr::read(&*start));
        model.brush.skybox = [b'q' as c_char; 128];
        q3t_setup(if noworld { null_mut() } else { model }, dedicated);
        let ok = f(null_mut(), c"model".as_ptr(), &mut *t, name.map_or(null(), |n| n.as_ptr()), warn, fallback, tf, mf);
        (ok, texture_contents(&*t), model.brush.skybox, log())
    };
    log();
    let a = run(C_q3_Mod_LoadTextureFromQ3Shader);
    let b = run(R_q3_Mod_LoadTextureFromQ3Shader);
    assert_eq!(a.3, b.3, "{name:?} calls and messages");
    assert_eq!((a.0, a.1 .2), (b.0, b.1 .2), "{name:?} result and pointers");
    assert!(a.2 == b.2, "{name:?} skybox");
    assert!(a.1 .1 == b.1 .1, "{name:?} passes");
    if let Some(i) = a.1 .0.iter().zip(&b.1 .0).position(|(a, b)| a != b) {
        panic!("{name:?}: texture differs at byte {i}: {} {}", a.1 .0[i], b.1 .0[i]);
    }
}

/// the C writes past shaderpasses for these: specular before diffuse
unsafe fn too_many_passes(name: &CStr) -> bool {
    use xrs::sys::{q3alphagen_e::*, q3rgbgen_e::*};
    let s = C_q3_Mod_LookupQ3Shader(name.as_ptr());
    if s.is_null() || (*s).numlayers < 2 {
        return false;
    }
    let l = &(&(*s).layers)[..(*s).numlayers as usize];
    let diffuse = l.iter().rposition(|l| l.rgbgen.rgbgen == Q3RGBGEN_LIGHTINGDIFFUSE).unwrap_or(0);
    let specular = l.iter().rposition(|l| l.alphagen.alphagen == Q3ALPHAGEN_LIGHTINGSPECULAR).unwrap_or(8);
    1 + diffuse + l.len().saturating_sub(specular + 1) > 8
}

#[test]
fn textures() {
    let _l = lock();
    let mut r = Rng(5);
    unsafe {
        let mut model: Box<model_t> = Box::new(zeroed());
        let mut made = 0;
        for round in 0..500 {
            random_cvars(&mut r);
            q3t_setcvar(0, 0.0);
            // shaders with many layers of the kinds that decide what is the material
            let mut s = String::new();
            for i in 0..12 {
                s += &format!("layers{i}\n{{\n");
                for _ in 0..r.n(3) {
                    line(&mut r, KEYWORDS, &mut s);
                }
                for k in 0..r.n(10) {
                    s += &format!("\n{{\nmap {}\n", if r.one_in(5) { "$lightmap".into() } else { format!("t{k}") });
                    if r.one_in(3) {
                        s += &format!("rgbgen {}\n", r.pick(&["vertex", "lightingdiffuse", "identity"]));
                    }
                    if r.one_in(3) {
                        s += &format!("alphagen {}\n", r.pick(&["vertex", "vertex", "lightingspecular"]));
                    }
                    s += r.pick(&["", "", "blendfunc blend\n", "blendfunc add\n", "alphafunc GE128\n", "blendfunc GL_DST_COLOR GL_SRC_COLOR\n", "blendfunc GL_ONE GL_ZERO\n"]);
                    s += "}\n";
                }
                s += "}\n";
            }
            for p in VALUES[0].1.split(' ').skip(round % 7) {
                s += &format!("parm{p}\n{{\nsurfaceparm {p}\nsurfaceparm {}\n{{\nmap x\n}}\n}}\n", word(&mut r, VALUES[0].1));
            }
            // last, as a broken one can end the file
            s += &script(&mut r, 6, 40);
            let names = load("textures", &[("scripts/custinfoparms.txt", CUSTOM.as_bytes()), ("scripts/a.shader", b""), ("scripts/b.shader", s.as_bytes())]);
            for n in &names {
                if !too_many_passes(n) {
                    texture(&mut r, Some(n), &mut model);
                    made += 1;
                }
            }
            for n in [c"noshader", c"", c"common/nodraw", c"textures/common/nodraw", c"textures/x1", c"textures/x2", c"textures/x3", c"a/very/very/very/very/very/very/very/very/very/very/very/very/very/long/name"] {
                texture(&mut r, Some(n), &mut model);
            }
            texture(&mut r, None, &mut model);
        }
        assert!(made > 10000, "{made}");
        // where the C overruns the array: 8 passes at most, the material first
        default_cvars();
        let layers: String = (0..8).map(|i| format!("{{\nmap t{i}\n{}}}\n", ["alphagen lightingspecular\n", "", "", "", "", "", "", "rgbgen lightingdiffuse\n"][i])).collect();
        load("overrun", &[("scripts/a.shader", format!("many\n{{\n{layers}}}\n").as_bytes())]);
        let mut t: Box<texture_t> = Box::new(zeroed());
        q3t_setup(null_mut(), false);
        assert!(R_q3_Mod_LoadTextureFromQ3Shader(null_mut(), c"m".as_ptr(), &mut *t, c"many".as_ptr(), true, true, 0, 0x40));
        assert!(t.shaderpasses.iter().all(|p| !p.is_null()) && t.materialshaderpass == t.shaderpasses[0] && t.backgroundshaderpass.is_null());
        assert_eq!(log().lines().map(|l| l.split(' ').nth(1).unwrap_or("").to_string()).filter(|s| !s.is_empty()).collect::<Vec<_>>(), ["t7", "t0", "t1", "t2", "t3", "t4", "t5", "t6"]);
    }
}

#[test]
fn skin_files() {
    let _l = lock();
    let mut r = Rng(3);
    unsafe {
        let mut model: Box<model_t> = Box::new(zeroed());
        for (d, s) in model.name.iter_mut().zip(b"models/m") {
            *d = *s as c_char;
        }
        for round in 0..5000 {
            let long = "n".repeat(140);
            let mut files = vec![];
            for _ in 0..r.n(4) {
                let mut s = String::new();
                for _ in 0..r.n(8) {
                    s += &match r.n(8) {
                        0 => format!("mesh{},", r.n(9)),
                        1 => format!("mesh{},models/x{}.tga", r.n(9), r.n(9)),
                        2 => "tag_head,".to_string(),
                        3 => format!("replace \"a b\" {}", word(&mut r, ODD)),
                        4 => "replace a b c".to_string(),
                        5 => (0..r.n(14)).map(|_| word(&mut r, ODD).to_string() + " ").collect(),
                        6 => format!("{long},{long}"),
                        _ => word(&mut r, "word replace tag_x // , \"\"").to_string(),
                    };
                    s += r.pick(&["\n", "\r\n", "\r", " ", "\n\n"]);
                }
                files.push(s);
            }
            q3t_setup(&mut *model, false);
            q3t_setcvar(1, r.one_in(2) as u8 as f32);
            let names: Vec<String> = (0..files.len()).map(|i| format!("models/m_{i}.skin")).collect();
            let list: Vec<(&str, &[u8])> = names.iter().zip(&files).map(|(n, f)| (&n[..], f.as_bytes())).collect();
            let items = |mut f: *mut SkinFile| {
                let mut v = vec![];
                while !f.is_null() {
                    let mut i = (*f).items;
                    v.push(vec![]);
                    while !i.is_null() {
                        v.last_mut().unwrap().push(((*i).name, (*i).replacement));
                        i = (*i).next;
                    }
                    f = (*f).next;
                }
                v
            };
            with_files(&list, || {
                log();
                model.numskins = 99;
                let a = items(C_q3_Mod_LoadSkinFiles());
                let (n, cl) = (model.numskins, log());
                model.numskins = 99;
                let b = items(R_q3_Mod_LoadSkinFiles());
                same_log(&format!("skins {round}"), &cl);
                assert!(a == b && n == model.numskins, "skins {round}: {files:?}");
            });
            if !files.is_empty() {
                same_token("skins");
            }
        }
    }
}

type Group = (c_uint, c_int, c_int, u32, bool, Option<CString>);
unsafe extern "C" fn group(i: c_uint, start: c_int, len: c_int, fps: f32, loop_: bool, name: *const c_char, pass: *mut c_void) {
    (*(pass as *mut Vec<Group>)).push((i, start, len, fps.to_bits(), loop_, if name.is_null() { None } else { Some(CStr::from_ptr(name).to_owned()) }));
}

#[test]
fn framegroups() {
    let _l = lock();
    let mut r = Rng(9);
    unsafe {
        let mut model: Box<model_t> = Box::new(zeroed());
        for round in 0..20000 {
            let mut s = String::new();
            for _ in 0..r.n(7) {
                for _ in 0..r.n(8) {
                    s += &match r.n(6) {
                        0 => word(&mut r, NUMBERS).to_string(),
                        1 => word(&mut r, ODD).to_string(),
                        _ => r.n(60).to_string(),
                    };
                    s += " ";
                }
                s += r.pick(&["", "// name", "/* c\n */", "99999999999 1"]);
                s += r.pick(&["\n", "\r\n", "\n\n"]);
            }
            s.truncate(s.len() - if s.is_empty() { 0 } else { r.n(3) });
            let text = c(s.as_bytes());
            let (mut a, mut b): (Vec<Group>, Vec<Group>) = (vec![], vec![]);
            log();
            let n = C_q3_parsegroups(text.as_ptr(), Some(group), &mut a as *mut _ as *mut c_void);
            let cl = log();
            assert_eq!(n, R_q3_parsegroups(text.as_ptr(), Some(group), &mut b as *mut _ as *mut c_void), "{s:?}");
            same_log("framegroups", &cl);
            same_token("framegroups");
            assert_eq!(a, b, "{s:?}");
            assert_eq!(C_q3_parsegroups(null(), None, null_mut()), R_q3_parsegroups(null(), None, null_mut()));
            if round % 10 == 0 {
                model.num_poses = 50;
                let mut run = |f: unsafe extern "C" fn(*mut model_t, *const c_char)| {
                    model.numframes = 0;
                    log();
                    f(&mut *model, text.as_ptr());
                    let scenes: &[animscene_t] = if model.numframes == 0 { &[] } else { std::slice::from_raw_parts(model.animscenes, model.numframes as usize) };
                    (scenes.iter().flat_map(|s| bytes(s).to_vec()).collect::<Vec<u8>>(), log())
                };
                assert!(run(C_q3_framegroupify) == run(R_q3_framegroupify), "{s:?}");
            }
        }
    }
}

fn random_float(r: &mut Rng) -> f32 {
    match r.n(12) {
        0 => f32::from_bits(r.u()),
        1 => r.pick(&[0.0, -0.0, f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, f32::MIN_POSITIVE, 1e-7, 5e-7, 1.0]),
        // ties: odd multiples of 2^-7 have 7 decimals ending in 5
        2 => (r.n(100000) as f32 * 2.0 + 1.0) / 128.0 * r.pick(&[1.0, -1.0]),
        3 => r.n(2000) as f32 - 1000.0,
        4 => (r.u() as f32) * 16.0,
        _ => (r.u() as f32 / u32::MAX as f32 - 0.5) * r.pick(&[1.0, 2.0, 100.0, 4096.0, 1e-4]),
    }
}

#[test]
fn numbers() {
    let mut r = Rng(1);
    unsafe {
        let mut buf = [0 as c_char; 128];
        let mut out = vec![];
        let same = |out: &[u8], what: &dyn std::fmt::Debug, buf: &[c_char; 128]| {
            let c = CStr::from_ptr(buf.as_ptr()).to_bytes();
            assert!(c == out, "{what:?}: {} {}", String::from_utf8_lossy(c), String::from_utf8_lossy(out));
        };
        for i in 0..3_000_000u32 {
            let v = if i < 1 << 20 { f32::from_bits(i << 12) } else { random_float(&mut r) };
            snprintf(buf.as_mut_ptr(), 128, c"%f".as_ptr(), v as f64);
            out.clear();
            push_float(&mut out, v);
            same(&out, &v, &buf);
        }
        for i in (-1200..1200).chain([i32::MIN, i32::MAX, 123456, -99999]) {
            snprintf(buf.as_mut_ptr(), 128, c"%3i|%i".as_ptr(), i, i);
            out.clear();
            push_int3(&mut out, i);
            out.push(b'|');
            push_int(&mut out, i);
            same(&out, &i, &buf);
        }
        let check = |s: &[u8]| {
            let s = c(s);
            let (a, b) = (atof(s.as_ptr()), parse_double(s.as_ptr()));
            assert!(a.to_bits() == b.to_bits(), "{s:?} {a} {b}");
        };
        for n in NUMBERS.split(' ') {
            check(n.as_bytes());
        }
        for _ in 0..2_000_000 {
            let s: Vec<u8> = if r.one_in(2) {
                (0..r.n(8)).map(|_| r.pick(b"0123456789..-+eExX naif")).collect()
            } else {
                let mut s: Vec<u8> = (0..1 + r.n(20)).map(|_| r.pick(b"0123456789")).collect();
                let i = r.n(s.len() + 1);
                s.insert(i, b'.');
                if r.one_in(3) {
                    s.insert(0, b'-');
                }
                s
            };
            check(&s);
        }
    }
}

/// A made-up model and what its pointers point to.
struct Model {
    model: Box<model_t>,
    _keep: Vec<Box<dyn std::any::Any>>,
}
fn keep<T: 'static>(v: Vec<T>, k: &mut Vec<Box<dyn std::any::Any>>) -> *mut T {
    let mut v = v.into_boxed_slice();
    let p = v.as_mut_ptr();
    k.push(Box::new(v));
    p
}
unsafe fn random_model(r: &mut Rng, vertices: usize, surfaces: usize, triangles: usize) -> Model {
    let mut k: Vec<Box<dyn std::any::Any>> = vec![];
    let mut m: Box<model_t> = Box::new(zeroed());
    let numtextures = 1 + r.n(400);
    let textures: Vec<texture_t> = (0..numtextures)
        .map(|i| {
            let mut t: texture_t = zeroed();
            let name = match i % 4 {
                0 if i < 8 => String::new(),
                1 => format!("textures/t{i}.tga"),
                2 => format!("textures/t{i}.tga.jpg"),
                _ => format!("textures/t{}", i / 2),
            };
            for (d, s) in t.name.iter_mut().zip(name.bytes()) {
                *d = s as c_char;
            }
            t
        })
        .collect();
    let textures = keep(textures, &mut k);
    let surfs: Vec<msurface_t> = (0..surfaces)
        .map(|i| {
            let mut s: msurface_t = zeroed();
            s.num_triangles = triangles as c_int;
            s.num_firsttriangle = (i * triangles) as c_int;
            s.num_vertices = r.n(50) as c_int;
            s.texture = if r.one_in(10) { null_mut() } else { textures.add(r.n(numtextures)) };
            s
        })
        .collect();
    m.num_surfaces = surfaces as c_int;
    m.data_surfaces = keep(surfs, &mut k);
    let mut fl = |n: usize, r: &mut Rng| keep((0..n * vertices).map(|_| random_float(r)).collect::<Vec<f32>>(), &mut k);
    m.surfmesh.num_vertices = vertices as c_int;
    m.surfmesh.data_vertex3f = fl(3, r);
    m.surfmesh.data_normal3f = fl(3, r);
    m.surfmesh.data_texcoordtexture2f = fl(2, r);
    m.surfmesh.data_element3i = keep((0..surfaces * triangles * 3).map(|_| r.n(vertices) as c_int).collect::<Vec<_>>(), &mut k);
    m.surfmesh.num_triangles = (surfaces * triangles) as c_int;
    let (bones, blends, poses) = (1 + r.n(20), 1 + r.n(30), 6);
    let names: Vec<aliasbone_t> = (0..bones)
        .map(|i| {
            let mut b: aliasbone_t = zeroed();
            for (d, s) in b.name.iter_mut().zip(format!("bone {i}").bytes()) {
                *d = s as c_char;
            }
            b.parent = i as c_int - 1;
            b
        })
        .collect();
    m.num_bones = bones as c_int;
    m.data_bones = keep(names, &mut k);
    m.num_poses = poses as c_int;
    m.num_posescale = 0.01;
    // unit-ish quaternions, some exactly along an axis
    let pose: Vec<i16> = (0..bones * poses * 7).map(|_| if r.one_in(4) { r.pick(&[0, 0, 32767, -32767]) } else { r.u() as i16 }).collect();
    m.data_poses7s = keep(pose, &mut k);
    m.surfmesh.blends = keep((0..vertices).map(|_| r.n(bones + blends) as u16).collect::<Vec<_>>(), &mut k);
    let weights = (0..blends).map(|_| blendweights_s { index: [r.n(bones) as u8, r.n(bones) as u8, r.n(bones) as u8, 3], influence: std::array::from_fn(|_| if r.one_in(2) { 0 } else { r.u() as u8 }) });
    m.surfmesh.data_blendweights = keep(weights.collect::<Vec<_>>(), &mut k);
    m.surfmesh.num_blends = blends as c_int;
    m.submodelsurfaces_end = surfaces as c_int;
    if r.one_in(2) {
        let n = 1 + r.n(4);
        let mut subs: Vec<*mut model_t> = vec![];
        for _ in 0..n {
            let mut s: Box<model_t> = Box::new(zeroed());
            s.submodelsurfaces_start = r.n(surfaces + 1) as c_int;
            s.submodelsurfaces_end = r.n(surfaces + 1) as c_int;
            subs.push(&mut *s);
            k.push(Box::new(s));
        }
        m.brush.numsubmodels = n as c_int;
        m.brush.submodels = keep(subs, &mut k);
    }
    Model { model: m, _keep: k }
}
unsafe fn written() -> Vec<u8> {
    let v = if q3t_numwritten == 0 { vec![] } else { std::slice::from_raw_parts(q3t_written, q3t_numwritten).to_vec() };
    q3t_numwritten = 0;
    v
}
unsafe fn same_files(what: &str, a: Vec<u8>) {
    let b = written();
    if a != b {
        let i = a.iter().zip(&b).position(|(a, b)| a != b).unwrap_or(a.len().min(b.len()));
        let show = |v: &[u8]| String::from_utf8_lossy(&v[i.saturating_sub(60)..(i + 40).min(v.len())]).into_owned();
        panic!("{what}: byte {i}\nC    {:?}\nRust {:?}", show(&a), show(&b));
    }
}

#[test]
fn decompile() {
    let _l = lock();
    let mut r = Rng(21);
    unsafe {
        for round in 0..150 {
            // the last ones outgrow the C's first buffer
            let (v, s, t) = if round < 140 { (1 + r.n(60), r.n(30), r.n(8)) } else { (12000, 300, 40) };
            let mut m = random_model(&mut r, v, s, t);
            let m = &mut *m.model;
            q3t_setcvar(12, (round & 1) as f32);
            log();
            written();
            C_q3_obj(m, c"a.obj".as_ptr(), c"a.mtl".as_ptr(), c"models/a.md3".as_ptr());
            let (f, cl) = (written(), log());
            R_q3_obj(m, c"a.obj".as_ptr(), c"a.mtl".as_ptr(), c"models/a.md3".as_ptr());
            same_files("obj", f);
            same_log("obj", &cl);
            let (first, num, tris) = (r.n(3) as c_int, r.n(6) as c_int, r.one_in(2));
            C_q3_smd(m, c"a.smd".as_ptr(), first, num, tris);
            let (f, cl) = (written(), log());
            R_q3_smd(m, c"a.smd".as_ptr(), first, num, tris);
            same_files("smd", f);
            same_log("smd", &cl);
        }
    }
}

/// the scripts of the installed game's data packs, in the order of names; empty if it isn't installed
fn installed() -> Vec<(String, Vec<u8>)> {
    let mut out = std::collections::BTreeMap::new();
    let mut packs: Vec<_> = std::fs::read_dir("/usr/share/xonotic/data").into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "pk3")).collect();
    packs.sort();
    for p in packs {
        let _ = scripts_of(&p, &mut out);
    }
    out.into_iter().collect()
}
/// adds a pack's scripts/*.shader and custinfoparms.txt; read-only
fn scripts_of(path: &std::path::Path, out: &mut std::collections::BTreeMap<String, Vec<u8>>) -> Option<()> {
    let f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let read = |at: u64, n: usize| {
        let mut b = vec![0u8; n];
        f.read_exact_at(&mut b, at).ok().map(|_| b)
    };
    let u16at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]) as usize;
    let u32at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
    let tail = read(size.saturating_sub(66000), size.min(66000) as usize)?;
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let dir = read(u32at(&tail, end + 16) as u64, u32at(&tail, end + 12))?;
    let mut i = 0;
    while i + 46 <= dir.len() {
        let (method, packed, full, name) = (u16at(&dir, i + 10), u32at(&dir, i + 20), u32at(&dir, i + 24), u16at(&dir, i + 28));
        let text = String::from_utf8_lossy(&dir[i + 46..i + 46 + name]).to_lowercase();
        if text.starts_with("scripts/") && (text.ends_with(".shader") || text.ends_with("/custinfoparms.txt")) {
            let at = u32at(&dir, i + 42) as u64;
            let head = read(at, 30)?;
            let mut data = read(at + 30 + (u16at(&head, 26) + u16at(&head, 28)) as u64, packed)?;
            if method == 8 {
                let mut raw = vec![0u8; full];
                assert_eq!(unsafe { q3t_inflate(data.as_ptr(), data.len(), raw.as_mut_ptr(), full) }, full as c_long);
                data = raw;
            }
            out.insert(text, data);
        }
        i += 46 + name + u16at(&dir, i + 30) + u16at(&dir, i + 32);
    }
    Some(())
}

#[test]
fn installed_scripts() {
    let _l = lock();
    let files = installed();
    if files.is_empty() {
        return;
    }
    let mut r = Rng(2);
    unsafe {
        let list: Vec<(&str, &[u8])> = files.iter().map(|f| (&f.0[..], &f.1[..])).collect();
        let mut model: Box<model_t> = Box::new(zeroed());
        for round in 0..3 {
            if round == 0 {
                default_cvars();
            } else {
                random_cvars(&mut r);
                q3t_setcvar(0, 0.0);
            }
            let names = load("installed", &list);
            println!("{} files, {} bytes, {} shaders", list.len(), list.iter().map(|f| f.1.len()).sum::<usize>(), names.len());
            for n in names.iter().filter(|n| !too_many_passes(n)) {
                texture(&mut r, Some(n), &mut model);
            }
        }
        // one by one, so that no message is lost in a full log
        default_cvars();
        for f in &list {
            load(f.0, &[*f]);
        }
    }
}

/// alternating, the best of `rounds`
fn race(what: &str, rounds: usize, mut c: impl FnMut(), mut rust: impl FnMut()) {
    let mut best = [Duration::MAX; 2];
    for _ in 0..rounds {
        let t = Instant::now();
        c();
        best[0] = best[0].min(t.elapsed());
        let t = Instant::now();
        rust();
        best[1] = best[1].min(t.elapsed());
    }
    println!("{what}: C {:?}, Rust {:?}, {:.2}x", best[0], best[1], best[0].as_secs_f64() / best[1].as_secs_f64());
}

#[test]
#[ignore]
fn bench() {
    let _l = lock();
    let mut r = Rng(4);
    unsafe {
        // big blocks always come from the system, as at the start of the game (M_MMAP_THRESHOLD)
        mallopt(-3, 131072);
        default_cvars();
        let mut files = installed();
        if files.is_empty() {
            files = (0..20).map(|i| (format!("scripts/{i:02}.shader"), script(&mut r, 100, 4000).into_bytes())).collect();
        }
        let list: Vec<(&str, &[u8])> = files.iter().map(|f| (&f.0[..], &f.1[..])).collect();
        with_files(&list, || {
            race("load all shaders", 12, || C_q3_Mod_LoadQ3Shaders(), || R_q3_Mod_LoadQ3Shaders());
            log();
        });
        let mut all = vec![null_mut(); 100000];
        let n = C_q3_shaders(all.as_mut_ptr(), all.len() as c_int) as usize;
        let mut names: Vec<CString> = all[..n].iter().map(|&s| CStr::from_ptr((*s).name.as_ptr()).to_owned()).collect();
        names.extend((0..n).map(|i| c(format!("textures/none/{i}").as_bytes())));
        for i in (1..names.len()).rev() {
            names.swap(i, r.n(i + 1));
        }
        let find = |f: unsafe extern "C" fn(*const c_char) -> *mut Shader| {
            for n in &names {
                std::hint::black_box(f(n.as_ptr()));
            }
        };
        race(&format!("{} lookups", names.len()), 200, || find(C_q3_Mod_LookupQ3Shader), || find(R_q3_Mod_LookupQ3Shader));
        let mut model: Box<model_t> = Box::new(zeroed());
        q3t_setup(&mut *model, false);
        // not in the loop: it would put the C's shader into the cache just before each call
        names.retain(|n| !too_many_passes(n));
        let make = |f: LoadTexture| {
            for n in &names {
                let mut t: MaybeUninit<texture_t> = MaybeUninit::zeroed();
                f(null_mut(), c"m".as_ptr(), t.as_mut_ptr(), n.as_ptr(), false, true, 0x302, 0x40);
            }
            log();
            C_q3_freeother();
            R_q3_freeother();
        };
        race("textures from shaders", 20, || make(C_q3_Mod_LoadTextureFromQ3Shader), || make(R_q3_Mod_LoadTextureFromQ3Shader));
        // without the engine's part (the fakes print), and with everything in the cache
        q3t_quiet = 1;
        race("the same, quiet", 20, || make(C_q3_Mod_LoadTextureFromQ3Shader), || make(R_q3_Mod_LoadTextureFromQ3Shader));
        names.retain(|n| !C_q3_Mod_LookupQ3Shader(n.as_ptr()).is_null());
        names.truncate(50);
        let make = |f: LoadTexture| {
            for _ in 0..20 {
                for n in &names {
                    let mut t: MaybeUninit<texture_t> = MaybeUninit::zeroed();
                    f(null_mut(), c"m".as_ptr(), t.as_mut_ptr(), n.as_ptr(), false, true, 0x302, 0x40);
                }
                C_q3_freeother();
                R_q3_freeother();
            }
        };
        race("50 shaders again and again, quiet", 100, || make(C_q3_Mod_LoadTextureFromQ3Shader), || make(R_q3_Mod_LoadTextureFromQ3Shader));
        q3t_quiet = 0;
        let groups: String = (0..200).map(|i| format!("{} 30 25.5 1 // anim{i}\n", i * 30)).collect();
        let groups = c(groups.as_bytes());
        race("framegroups", 500, || _ = C_q3_parsegroups(groups.as_ptr(), None, null_mut()), || _ = R_q3_parsegroups(groups.as_ptr(), None, null_mut()));
        let skin: String = (0..100).map(|i| format!("mesh{i},textures/models/skin{i}.tga\n")).collect();
        for (d, s) in model.name.iter_mut().zip(b"m") {
            *d = *s as c_char;
        }
        with_files(&[("m_0.skin", skin.as_bytes())], || race("skin file", 500, || _ = C_q3_Mod_LoadSkinFiles(), || _ = R_q3_Mod_LoadSkinFiles()));
        let mut m = random_model(&mut r, 20000, 100, 300);
        let m: *mut model_t = &mut *m.model;
        let name = c"a".as_ptr();
        race("obj", 10, || { C_q3_obj(m, name, name, name); q3t_numwritten = 0 }, || { R_q3_obj(m, name, name, name); q3t_numwritten = 0 });
        race("smd", 10, || { C_q3_smd(m, name, 0, 6, true); q3t_numwritten = 0 }, || { R_q3_smd(m, name, 0, 6, true); q3t_numwritten = 0 });
        log();
    }
}
