// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! cmd.c and cvar.c as the original C against the same files with the Rust port, in a small engine that logs
//! everything they do to it (difftest/cmdcvar_harness.c). Both get the same calls; logs and state must be equal.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CString};
use std::sync::Mutex;
#[allow(unused_imports)]
use xrs::cmdcvar; // (links the reference C)

macro_rules! sides {
    ($($field:ident: $r:ident $x:ident ($($a:ident: $t:ty),*) $(-> $ret:ty)?;)*) => {
        unsafe extern "C" { $(fn $r($($a: $t),*) $(-> $ret)?; fn $x($($a: $t),*) $(-> $ret)?;)* }
        #[allow(dead_code)]
        #[derive(Clone, Copy)]
        struct Side { $($field: unsafe extern "C" fn($($t),*) $(-> $ret)?),* }
        static C: Side = Side { $($field: $r),* };
        static RUST: Side = Side { $($field: $x),* };
    };
}
sides! {
    log: cmdref_Cmd_H_Log cmdxrs_Cmd_H_Log (n: *mut usize) -> *const u8;
    clear_log: cmdref_Cmd_H_ClearLog cmdxrs_Cmd_H_ClearLog ();
    file: cmdref_Cmd_H_File cmdxrs_Cmd_H_File (name: *const c_char, text: *const c_char);
    init: cmdref_Cmd_H_Init cmdxrs_Cmd_H_Init (dedicated: c_int, extra: c_int);
    autocvar: cmdref_Cmd_H_AutoCvar cmdxrs_Cmd_H_AutoCvar (name: *const c_char);
    dump: cmdref_Cmd_H_Dump cmdxrs_Cmd_H_Dump (deep: c_int);
    add: cmdref_Cmd_H_AddText cmdxrs_Cmd_H_AddText (client: c_int, s: *const c_char);
    insert: cmdref_Cmd_H_InsertText cmdxrs_Cmd_H_InsertText (client: c_int, s: *const c_char);
    execute: cmdref_Cmd_H_Execute cmdxrs_Cmd_H_Execute (client: c_int, s: *const c_char);
    frame: cmdref_Cmd_H_Frame cmdxrs_Cmd_H_Frame (dt: f64, input: *const c_char);
    command_line: cmdref_Cmd_H_CommandLine cmdxrs_Cmd_H_CommandLine (argc: c_int, argv: *const *const c_char);
    clear: cmdref_Cmd_H_Clear cmdxrs_Cmd_H_Clear ();
    state: cmdref_Cmd_H_State cmdxrs_Cmd_H_State (restore: c_int);
    add_qc: cmdref_Cmd_H_AddQC cmdxrs_Cmd_H_AddQC (name: *const c_char);
    add_engine: cmdref_Cmd_H_AddEngine cmdxrs_Cmd_H_AddEngine (name: *const c_char);
    clear_qc: cmdref_Cmd_H_ClearQC cmdxrs_Cmd_H_ClearQC ();
    write: cmdref_Cmd_H_Write cmdxrs_Cmd_H_Write ();
    query: cmdref_Cmd_H_Query cmdxrs_Cmd_H_Query (s: *const c_char, flags: u32);
    set_value: cmdref_Cmd_H_SetValue cmdxrs_Cmd_H_SetValue (name: *const c_char, value: f32);
    set: cmdref_Cmd_H_Set cmdxrs_Cmd_H_Set (name: *const c_char, value: *const c_char);
    preprocess: cmdref_Cmd_H_Preprocess cmdxrs_Cmd_H_Preprocess (args: *const c_char, s: *const c_char, size: u32, aliased: c_int);
    quote: cmdref_Cmd_H_Quote cmdxrs_Cmd_H_Quote (s: *const c_char, set: *const c_char, size: usize, putquotes: c_int);
    many_commands: cmdref_Cmd_H_ManyCommands cmdxrs_Cmd_H_ManyCommands (n: c_int);
    bench_find: cmdref_Cmd_H_BenchFind cmdxrs_Cmd_H_BenchFind (names: *const *const c_char, n: c_int, rounds: c_int) -> f32;
    bench_value: cmdref_Cmd_H_BenchValue cmdxrs_Cmd_H_BenchValue (names: *const *const c_char, n: c_int, rounds: c_int) -> f32;
    bench_preprocess: cmdref_Cmd_H_BenchPreprocess cmdxrs_Cmd_H_BenchPreprocess (texts: *const *const c_char, n: c_int, rounds: c_int);
}

/// both engines are global state
static LOCK: Mutex<()> = Mutex::new(());

fn log(side: &Side) -> &'static [u8] {
    let mut n = 0;
    unsafe {
        let p = (side.log)(&mut n);
        if n == 0 { &[] } else { std::slice::from_raw_parts(p, n) }
    }
}

/// does the same to both and compares what they did. Returns the log.
fn both(what: &str, f: impl Fn(&Side)) -> &'static [u8] {
    for side in [&C, &RUST] {
        unsafe { (side.clear_log)() };
        f(side);
    }
    let (a, b) = (log(&C), log(&RUST));
    if a != b {
        let i = a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        let show = |s: &[u8]| String::from_utf8_lossy(&s[i.saturating_sub(300)..(i + 200).min(s.len())]).replace('\u{1}', "\n  ");
        panic!("differs at {i} of {} / {} after {what:.2000}\nC:\n  {}\nRust:\n  {}", a.len(), b.len(), show(a), show(b));
    }
    a
}

fn cstr(s: &[u8]) -> CString {
    CString::new(s.iter().map(|c| if *c == 0 { 1 } else { *c }).collect::<Vec<_>>()).unwrap()
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545F4914F6CDD1D) >> 16
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    fn pick<'a>(&mut self, s: &[&'a str]) -> &'a str {
        s[self.below(s.len())]
    }
}

const COMMANDS: &[&str] = &[
    "echo", "alias", "unalias", "set", "seta", "unset", "toggle", "wait", "defer", "exec", "cmdlist", "cvarlist", "apropos", "find", "zz_last", "ZZ_Last", "+attack", "say", "tell", "god", "userinfo", "nested", "NESTED2", "insert", "null", "qc_one", "QC_One", "qc_two", "\"alias\"", "stuffcmds",
    "cvar_lockdefaults", "cvar_resettodefaults_all", "cvar_resettodefaults_nosaveonly", "cvar_resettodefaults_saveonly", "in_bind", "bind", "unknown", "al1", "AL1", "al2", "al3", "loop",
];
const VARS: &[&str] = &[
    "sv_gravity", "sensitivity", "sv_maxspeed", "_cl_name", "rcon_password", "version", "sv_only", "cl_only", "Upper_Case", "upper_case", "vec", "flt", "str", "indirect", "x", "late", "g_alias", "sv_a_alias", "m_speed", "cl_alias", "user1", "user2", "user-3", "auto_1", "a", "b", "nothing", "5", "1-", "#",
    "a_very_long_name_of_a_cvar_that_goes_on_and_on_for_more_than_sixty_four_characters_in_all",
];
const VALUES: &[&str] = &[
    "0", "1", "2", "-1", "-7", "5000", "1.5", "1e9", "-3e10", "nan", "inf", "0x1F", "", "\"\"", "\"a b\"", "\"1 2 3\"", "\" 4  5\"", "\"7\t8\n9 10\"", "\"say \\\"hi\\\"\"", "a\\b", "\"$x\"", "$$x", "indirect", "\"semi;colon\"", "//no", "http://x.y/z", "\"// quoted\"", "/", "*", "sv_*", "s?", "\u{e9}", "+0", ".5", "1..2", "-parm",
    "4294967296", "2147483648", "-2147483648", "\"unclosed", "\"back\\",
];
const EXPANSIONS: &[&str] = &[
    "$", "$$", "$$$", "$x", "$sv_gravity", "${sv_gravity}", "${str asis}", "${str q}", "${Upper_Case}", "$Upper_Case", "${Upper_Case asis}", "${Upper_Case q}", "${$indirect}", "$indirect", "${$indirect asis}", "${$nothing}", "${$}", "${}", "${ }", "${ q}", "${nothing}", "${nothing ?}", "${nothing !}", "${nothing q ?}", "${nothing ? ! asis}",
    "${str as is}", "${str what}", "${str}", "$rcon_password", "${rcon_password ?}", "$1", "$2", "$0", "$9", "$*", "$#", "$1-", "$2-", "${2-}", "${2- q}", "${* q}", "${*}", "${1- asis}", "${1 !}", "${9 ?}", "${#}", "${-}", "$-", "$-1-", "${-5}", "${+1}", "${\t1}", "${01}", "${99999999999999999999}", "${99999999999999999999-}", "${2-x}", "${1--}",
    "${unclosed", "$nothing", "$user1", "$user-3", "$auto_1", "$vec", "${vec asis}", "$5", "${$user1}", "$g_alias", "$late", "$ x", "$;", "${$#}", "${$1}", "${$1-}", "$x$x", "${x?}", "$\u{e9}",
];

fn word(r: &mut Rng) -> String {
    match r.below(12) {
        0..=2 => r.pick(VARS).into(),
        3..=5 => r.pick(VALUES).into(),
        6..=8 => r.pick(EXPANSIONS).into(),
        9 => format!("\"{} {}\"", r.pick(EXPANSIONS), r.pick(VALUES).replace('"', "\\\"")),
        10 => r.pick(COMMANDS).into(),
        _ => {
            let n = r.below(12);
            (0..n).map(|_| *[b'a', b'"', b'\\', b'$', b';', b'/', b'/', b' ', b'\t', b'\n', b'\r', b'{', b'}', b'1', b'-', b'*', b'?', b'!', 0x7f].get(r.below(22)).unwrap_or(&b'z') as char).collect()
        }
    }
}

fn command(r: &mut Rng) -> String {
    let mut s = String::new();
    match r.below(14) {
        0..=2 => {
            let name = if r.one_in(20) { "\"\"" } else { r.pick(VARS) };
            s += &format!("{} {name} {}", r.pick(&["set", "seta", "SET", "$x set"]), word(r));
        }
        3 => s += &format!("{} {}", r.pick(VARS), word(r)),
        4 => s += r.pick(VARS),
        5 | 6 => {
            let name = r.pick(&["al1", "al2", "al3", "loop", "AL1", "echo", "x", "a_name_that_is_much_too_long_for_an_alias", "a_name_of_31_characters_1234567"]);
            let (a, b) = (command(r), command(r));
            s += &match r.below(4) {
                0 => format!("alias {name} \"{}; {}\"", a.replace('"', "\\\""), b.replace('"', "\\\"")),
                1 => format!("\"alias\" {name} \"{}\"", a.replace('"', "\\\"")),
                2 => format!("alias {name} {a}"),
                _ => format!("alias {name} \"{} $1 ${{2- q}}; al2 $*; {}\"", r.pick(COMMANDS), r.pick(EXPANSIONS)),
            };
        }
        7 => s += &format!("defer {} \"{} {}\"", r.pick(&["0", "0.1", "1", "-1", "x", "1e30", "clear"]), r.pick(COMMANDS), word(r)),
        8 => s += &format!("toggle {} {} {}", r.pick(VARS), r.pick(&["", "0", "2", "a", "0 1 2", "1 $x 5", "800 -1 800"]), r.pick(&["", "", "3"])),
        9 => s += &format!("unset {} {}", r.pick(VARS), r.pick(VARS)),
        _ => {
            s += r.pick(COMMANDS);
            for _ in 0..r.below(5) {
                s += r.pick(&[" ", " ", " ", "\t", "  "]);
                s += &word(r);
            }
        }
    }
    if r.one_in(12) {
        s += r.pick(&[" // a comment; $x \"", "//no comment", " //", "\t// x"]);
    }
    s
}

fn text(r: &mut Rng) -> String {
    let mut s = String::new();
    for _ in 0..1 + r.below(4) {
        s += r.pick(&["", "", "", " ", "\t", ";", "\r\n"]);
        s += &command(r);
        s += r.pick(&["\n", "\n", ";", "; ", "\r\n", "\r", ""]);
    }
    s
}

/// a message that must have been seen, so the test knows it got there
struct Seen(Vec<(&'static str, bool)>);
impl Seen {
    fn new(s: &[&'static str]) -> Seen {
        Seen(s.iter().map(|s| (*s, false)).collect())
    }
    fn look(&mut self, log: &[u8]) {
        for (s, seen) in self.0.iter_mut().filter(|s| !s.1) {
            *seen = log.windows(s.len()).any(|w| w == s.as_bytes());
        }
    }
    fn check(self) {
        let missing: Vec<_> = self.0.iter().filter(|s| !s.1).map(|s| s.0).collect();
        assert!(missing.is_empty(), "never seen: {missing:?}");
    }
}

#[test]
fn random_commands_match() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = Seen::new(&[
        "run src 0", "run src 1", "is not defined", "cannot be deleted", "it is an autocvar", "is read-only", "alias not found", "Alias name is too long", "Current alias commands", "Could not expand $\n", "Error: Could not expand", "in alias", "Unknown variable function", "Unknown command", "tried to execute",
        "runaway loop", "is a command", "invalid variable name", "not found\n", "callback:", "setinfo:", "string:9=", "forward:", "csqc:", "svqc:", "No cheats", "changed to", "matching \"", "beginning with", "results", "No commands are pending", "-> In", "replacing existing allocated cvar", "already defined", "cannot set unregistered",
        "Restoring cvar", "deleted.", "reset.", "Restoring alias", "Destroying alias", "Destroying command", "Adding QC override", "wrong number of parameters", "********", "alias of", "input too large", "nested done", "execing", "seta \"", "second zz_last", "second ZZ_Last", "second al1",
    ]);
    for (name, content) in [("a.cfg", "echo in a file\nset user1 \"1 2\" // comment\nal1 x y\nexec b.cfg"), ("b.cfg", "seta user2 5;wait\n\"alias\" al3 \"echo $x ${user1 asis}\"\nlast line without end"), ("default.cfg", "sv_gravity 700\nset from_default 1\n")] {
        both("file", |s| unsafe { (s.file)(cstr(name.as_bytes()).as_ptr(), cstr(content.as_bytes()).as_ptr()) });
    }
    for seed in 1..=80u64 {
        let mut r = Rng(seed * 0x9E3779B97F4A7C15);
        seen.look(both("init", |s| unsafe {
            (s.init)((seed % 5 == 0) as c_int, (seed % 3 == 0) as c_int);
            (s.dump)(1);
        }));
        for step in 0..120 {
            let t = match r.below(40) {
                0 => format!("exec {}\n", r.pick(&["a.cfg", "b.cfg", "default.cfg", "none.cfg", "config.cfg"])),
                _ => text(&mut r),
            };
            let what = format!("seed {seed} step {step}: {t:?}");
            let c = cstr(t.as_bytes());
            let client = r.one_in(15) as c_int;
            let (kind, dt) = (r.below(30), [0.001, 0.05, 0.3, 2.0, 4000.0, -1.0][r.below(6)]);
            let name = cstr(r.pick(VARS).as_bytes());
            let value = [0.0, -0.0, 1.0, 0.1, -17.0, 123456.79, 2147483648.0, -2147483648.0, 3e10, f32::NAN, f32::INFINITY, 1e-10, 16777217.0][r.below(13)];
            let late = cstr(r.pick(&["zz_last", "ZZ_LAST", "nested", "Say", "insert", "al1", "unknown", "x"]).as_bytes());
            let qc = cstr(r.pick(&["qc_one", "qc_two", "echo", "Zulu", "say", "x"]).as_bytes());
            seen.look(both(&what, |s| unsafe {
                match kind {
                    0..=13 => (s.add)(client, c.as_ptr()),
                    14..=18 => (s.insert)(client, c.as_ptr()),
                    19..=22 => (s.execute)(client, c.as_ptr()),
                    23 => (s.set_value)(name.as_ptr(), value),
                    24 => (s.set)(name.as_ptr(), c.as_ptr()),
                    25 => (s.add_qc)(qc.as_ptr()),
                    26 if step % 4 == 1 => (s.add_engine)(late.as_ptr()),
                    26 if step % 4 == 0 => (s.clear_qc)(),
                    27 if step > 20 => (s.state)((step % 3 != 0) as c_int),
                    28 => (s.autocvar)(name.as_ptr()),
                    29 if step % 5 == 0 => (s.clear)(),
                    _ => {}
                }
                (s.dump)(0);
                if step % 2 == 1 {
                    (s.frame)(dt, if kind == 5 { c.as_ptr() } else { std::ptr::null() });
                }
                (s.dump)((step % 5 == 0) as c_int);
                if step % 10 == 0 {
                    (s.write)();
                }
            }));
        }
        // the buffer has a limit
        let big = cstr("echo 1234567890 1234567890\n".repeat(9000).as_bytes());
        seen.look(both("big text", |s| unsafe {
            for _ in 0..4 {
                (s.add)(0, big.as_ptr());
                (s.insert)(0, big.as_ptr());
            }
            (s.clear)();
            for c in [c"god", c"say hello", c"tell", c"userinfo x", c"echo no", c"al1"] {
                (s.execute)(1, c.as_ptr());
            }
            (s.dump)(1);
        }));
    }
    seen.check();
}

#[test]
fn names_and_expansion_match() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(77);
    both("init", |s| unsafe {
        (s.init)(0, 0);
        for q in [c"qc_one", c"echo", c"Zulu"] {
            (s.add_qc)(q.as_ptr());
        }
        (s.execute)(0, c"alias al1 \"echo 1\"".as_ptr());
        (s.execute)(0, c"alias AL2 \"echo 2\"".as_ptr());
        (s.execute)(0, c"alias sv_x \"echo 3\"".as_ptr());
    });
    // names of every length, deleted again in another order; the list stays sorted
    for i in 0..3000 {
        let n = r.below(40);
        let mut name: Vec<u8> = (0..n).map(|_| *b"abcABC_019-~".get(r.below(14)).unwrap_or(&0xe4)).collect();
        if r.one_in(8) {
            name = r.pick(VARS).into();
        }
        name.truncate(if r.one_in(3) { r.below(6) } else { 99 });
        let (n, kind) = (cstr(&name), r.below(6));
        let command = |c: &str| cstr(&[format!("{c} \"").as_bytes(), &name, b"\" 1 what"].concat());
        let (add, del) = (command("seta"), command("unset"));
        let flags = [!0, 1, 2, 3, 1 << 5, 1 << 31, 0][r.below(7)];
        both(&format!("name {:?}", String::from_utf8_lossy(&name)), |s| unsafe {
            match kind {
                0..=2 => (s.execute)(0, add.as_ptr()),
                3 => (s.execute)(0, del.as_ptr()),
                _ => {}
            }
            (s.query)(n.as_ptr(), flags);
            if i % 100 == 0 {
                (s.dump)(1);
                (s.write)();
            }
        });
    }
    let long = |r: &mut Rng, n: usize| -> String {
        let piece = word(r) + "x";
        piece.repeat(n / piece.len() + 1)
    };
    for i in 0..60000 {
        let mut t: String = (0..1 + r.below(6)).map(|_| if r.one_in(2) { r.pick(EXPANSIONS).to_string() } else { word(&mut r) + " " }).collect();
        if i % 200 == 0 {
            // values, names and texts as long as the buffers
            let n = 16370 + r.below(30);
            t = match r.below(5) {
                0 => long(&mut r, n),
                1 => format!("${}", "a".repeat(n)),
                2 => format!("${{{} ?}}$x", "a".repeat(n)),
                3 => {
                    let v = cstr(&[&b"\"\\\"$x"[r.below(5)..].repeat(17000)[..n], b"\"\\"].concat());
                    both("long value", |s| unsafe { (s.set)(c"str".as_ptr(), v.as_ptr()) });
                    "$str$str".into()
                }
                _ => format!("{}$x\"\\", "y".repeat(n)),
            };
        }
        if i % 200 == 7 {
            both("short value", |s| unsafe { (s.set)(c"str".as_ptr(), c"a \"b\" \\c $d".as_ptr()) });
        }
        let args = format!("al1 {} {}", word(&mut r), word(&mut r));
        let (t, a) = (cstr(t.as_bytes()), cstr(args.as_bytes()));
        let size = if r.one_in(4) { r.below(40) as u32 } else { 16384 - 2 * r.below(2) as u32 };
        let (set, q, qsize) = (cstr(r.pick(&["\"\\", "\"\\$", "$", "", "\"", "\\", "\\$"]).as_bytes()), r.below(2) as c_int, 1 + if r.one_in(3) { r.below(30) } else { 16383 });
        both(&format!("{args:?} {t:?} size {size}"), |s| unsafe {
            (s.preprocess)(a.as_ptr(), t.as_ptr(), size, (i % 3) as c_int);
            (s.quote)(t.as_ptr(), set.as_ptr(), qsize, q);
        });
    }
}

#[test]
fn limits_match() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut seen = Seen::new(&["ran out of 16464", "src string"]);
    for n in [16300, 16370, 16375, 16376, 16377, 16378, 16379, 16380, 16381, 16382, 16383, 16384, 16400, 16440, 16460, 40000] {
        let word = "w".repeat(n);
        for t in [
            format!("alias big {word}\nbig 1 2"),
            format!("alias big \"$x$x {word}$1\"\nbig 1 $$2"),
            format!("alias big a {word}\nalias big\nalias"),
            format!("nested zz_last {word}\nset user1 {word}\nset {word} 1\n\"set\" user2 \"{}\"", "\\\"".repeat(n / 2)),
            format!("seta {word} {word}\nseta user1 \"{}\"\ncvarlist {word}\napropos {word}", "$".repeat(n / 2)),
            format!("zz_last {}", "a ".repeat(n / 100)),
            format!("alias n {}", "a\"\" ".repeat(n / 200)),
        ] {
            let c = cstr(t.as_bytes());
            seen.look(both(&format!("length {n}: {:.60}", t), |s| unsafe {
                (s.init)(0, 0);
                (s.add)(0, c.as_ptr());
                (s.frame)(0.1, std::ptr::null());
                for l in t.lines() {
                    (s.execute)(0, cstr(l.as_bytes()).as_ptr());
                }
                (s.dump)(1);
                (s.write)();
            }));
        }
    }
    seen.check();
}

#[test]
fn command_lines_match() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(9);
    let mut ran = 0;
    both("init", |s| unsafe { (s.init)(0, 0) });
    for round in 0..20000 {
        let args: Vec<Option<CString>> = (0..r.below(12))
            .map(|_| {
                let long = [3000, 9000, 16000, 16390][r.below(4)];
                Some(match r.below(9) {
                    0 | 1 => cstr(format!("+{}", r.pick(COMMANDS)).as_bytes()),
                    2 => cstr(r.pick(&["+", "-", "+5", "-1.5", "-x", "", " ", "+set", "+-", "a b", "+a b", "+9lives"]).as_bytes()),
                    3 if r.one_in(9) => cstr(&vec![b'w'; long]),
                    4 if r.one_in(9) => cstr(format!("+{}", "c".repeat(long)).as_bytes()),
                    5 if r.one_in(5) => return None,
                    _ => cstr(word(&mut r).as_bytes()),
                })
            })
            .collect();
        let argv: Vec<_> = args.iter().map(|a| a.as_ref().map_or(std::ptr::null(), |a| a.as_ptr())).collect();
        let l = both(&format!("round {round}: {args:?}"), |s| unsafe {
            (s.command_line)(argv.len() as c_int, argv.as_ptr());
            (s.dump)(0);
            (s.clear)();
        });
        ran += l.windows(10).any(|w| w.starts_with(b"1 0.000000")) as u32;
    }
    assert!(ran > 5000, "{ran}");
}

/// where the original reads or writes memory it must not, the port has a defined result
#[test]
fn unsafe_cases_are_safe() {
    unsafe extern "C" {
        fn cmdxrs_Cmd_H_Unsafe() -> c_int;
    }
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(unsafe { cmdxrs_Cmd_H_Unsafe() }, 0);
}

/// the .cfg files of the installed game, read only; empty if there is none (or no unzip)
fn configs() -> Vec<(String, Vec<u8>)> {
    let pk3 = "/usr/share/xonotic/data/xonotic-rsync-data.pk3";
    let run = |args: &[&str]| std::process::Command::new("unzip").args(args).output().ok().filter(|o| o.status.success()).map(|o| o.stdout);
    if !std::path::Path::new(pk3).exists() {
        return Vec::new();
    }
    let Some(names) = run(&["-Z1", pk3, "*.cfg"]) else { return Vec::new() };
    String::from_utf8_lossy(&names).lines().filter_map(|n| Some((n.to_string(), run(&["-p", pk3, n])?))).collect()
}

#[test]
fn installed_configs_match() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let files = configs();
    if files.is_empty() {
        return;
    }
    for (name, content) in &files {
        both("file", |s| unsafe { (s.file)(cstr(name.as_bytes()).as_ptr(), cstr(content).as_ptr()) });
    }
    for dedicated in [0, 1] {
        both("init", |s| unsafe { (s.init)(dedicated, 0) });
        for name in ["quake.rc", "default.cfg", "xonotic-server.cfg", "xonotic-client.cfg", "hud_luma.cfg"] {
            let c = cstr(format!("exec {name}\n").as_bytes());
            let l = both(name, |s| unsafe {
                (s.add)(0, c.as_ptr());
                for _ in 0..5 {
                    (s.frame)(0.5, std::ptr::null());
                }
                (s.dump)(1);
                (s.write)();
            });
            println!("{name}: {} MB of log", l.len() >> 20);
        }
        both("lists", |s| unsafe {
            for l in [c"cvarlist g_*", c"cvarlist cl_", c"apropos weapon", c"alias", c"cvar_resettodefaults_all", c"cvar_resettodefaults_saveonly"] {
                (s.execute)(0, l.as_ptr());
            }
            (s.dump)(1);
        });
    }
}

/// `cargo test --release -p xrs --features difftest --test cmdcvar_diff -- --ignored --nocapture`
#[test]
#[ignore]
fn bench() {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let compare = |what: &str, rounds: usize, f: &dyn Fn(&Side)| {
        let mut best = [f64::MAX; 2];
        for i in 0..rounds * 2 {
            let t = std::time::Instant::now();
            f([&C, &RUST][i % 2]);
            best[i % 2] = best[i % 2].min(t.elapsed().as_secs_f64());
        }
        println!("{what:44} C {:9.1} us  Rust {:9.1} us  {:.2}x", best[0] * 1e6, best[1] * 1e6, best[0] / best[1]);
    };
    let files = configs();
    for s in [&C, &RUST] {
        for (name, content) in &files {
            unsafe { (s.file)(cstr(name.as_bytes()).as_ptr(), cstr(content).as_ptr()) };
        }
    }
    let load = |s: &Side| unsafe {
        (s.init)(0, 0);
        for name in ["xonotic-server.cfg", "xonotic-client.cfg"] {
            (s.add)(0, cstr(format!("exec {name}\n").as_bytes()).as_ptr());
            for _ in 0..5 {
                (s.frame)(0.5, std::ptr::null());
            }
        }
        (s.clear_log)();
    };
    if !files.is_empty() {
        compare("run server and client configs", 12, &load);
    }
    for s in [&C, &RUST] {
        load(s);
        unsafe {
            // (some more, for machines without the game)
            for i in 0..2000 {
                (s.execute)(0, cstr(format!("seta g_some_cvar_{} {}", i * 7919 % 2000, i).as_bytes()).as_ptr());
            }
            (s.clear_log)();
            (s.dump)(1);
        }
    }
    // (each cvar follows the raw numbers of the one before)
    let names: Vec<CString> = String::from_utf8_lossy(log(&C)).split('\u{1}').filter_map(|l| Some(cstr(l.split_once("cvar ")?.1.split_once('=').filter(|x| x.1.contains(" flags "))?.0.as_bytes()))).collect();
    let mut all: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();
    let mut r = Rng(5);
    for i in (1..all.len()).rev() {
        all.swap(i, r.below(i + 1));
    }
    let missing: Vec<CString> = names.iter().map(|n| cstr(&[n.as_bytes(), b"_x"].concat())).collect();
    let missing: Vec<*const c_char> = missing.iter().map(|n| n.as_ptr()).collect();
    println!("{} cvars", all.len());
    for (what, n, rounds) in [("100 names", 100, 100), ("1000 names", 1000, 10), ("all names", all.len(), 2)] {
        let n = n.min(all.len()) as c_int;
        compare(&format!("find, {what}"), 300, &|s| unsafe { _ = std::hint::black_box((s.bench_find)(all.as_ptr(), n, rounds)) });
        compare(&format!("value, {what}"), 300, &|s| unsafe { _ = std::hint::black_box((s.bench_value)(all.as_ptr(), n, rounds)) });
    }
    compare("find, no such cvar", 300, &|s| unsafe { _ = std::hint::black_box((s.bench_find)(missing.as_ptr(), 1000.min(missing.len()) as c_int, 10)) });
    // a frame's lookups find the caches full of other things
    let junk = std::cell::RefCell::new(vec![0u64; 3 << 20]);
    let mut best = [f64::MAX; 2];
    for i in 0..120 {
        junk.borrow_mut().iter_mut().for_each(|x| *x += 1);
        let t = std::time::Instant::now();
        unsafe { std::hint::black_box(([&C, &RUST][i % 2].bench_value)(all.as_ptr(), 200.min(all.len()) as c_int, 1)) };
        best[i % 2] = best[i % 2].min(t.elapsed().as_secs_f64());
    }
    println!("value, 200 names, cold caches: C {:.1} us, Rust {:.1} us, {:.2}x", best[0] * 1e6, best[1] * 1e6, best[0] / best[1]);

    let texts: Vec<CString> = ["+forward", "impulse 5", "cl_cmd hud save \"my hud\" $x", "set user1 \"${sv_gravity asis} and $sensitivity\"", "echo a longer line of text without any expansion in it, as most lines of a config file are"].iter().map(|s| cstr(s.as_bytes())).collect();
    let texts: Vec<*const c_char> = texts.iter().map(|t| t.as_ptr()).collect();
    compare("preprocess 5 lines", 300, &|s| unsafe { (s.bench_preprocess)(texts.as_ptr(), 5, 200) });
    let lines = cstr("+forward\nimpulse 5\n-forward\nset user1 5; toggle user1\ncl_autoswitch 1\n".repeat(20).as_bytes());
    compare("run 120 short commands", 300, &|s| unsafe {
        (s.add)(0, lines.as_ptr());
        (s.frame)(0.01, std::ptr::null());
        (s.clear_log)();
    });
    compare("write the config", 100, &|s| unsafe {
        (s.write)();
        (s.clear_log)();
    });
    compare("complete \"g_\"", 100, &|s| unsafe {
        (s.query)(c"g_b".as_ptr(), !0);
        (s.clear_log)();
    });
    compare("add 400 commands", 30, &|s| unsafe {
        (s.init)(0, 0);
        (s.many_commands)(400);
        (s.clear_log)();
    });
    // the bench so far emptied both
    for s in [&C, &RUST] {
        for i in 0..600 {
            unsafe { (s.execute)(0, cstr(format!("alias al_{i} \"wait_{i}\"").as_bytes()).as_ptr()) };
        }
    }
    let lines = cstr((0..100).map(|i| format!("cmd_{:x} 1 2\nsv_gravity {i}\n", i * 4 * 7919 % 4099)).collect::<String>().as_bytes());
    compare("run 200 commands of 430, with 600 aliases", 200, &|s| unsafe {
        (s.add)(0, lines.as_ptr());
        (s.frame)(0.01, std::ptr::null());
        (s.clear_log)();
    });
}
