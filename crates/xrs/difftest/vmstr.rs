// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/vmstr_diff.rs: the string functions of com_infostring.c, common.c, utf8lib.c and prvm_cmds.c,
// compiled twice from the same text: as the engine's original C (prefix C_) and with XRS_RUST defined (prefix R_), the
// thin C around the Rust. So the test covers that glue too. What both need of the engine (tempstrings, warnings, string
// buffers) is replaced by functions that write everything to a log.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// builtins, called through a table (tests/vmstr_diff.rs has the same list)
const VM: [&str; 27] = [
    "VM_ftos", "VM_substring", "VM_strreplace", "VM_strireplace", "VM_tokenizebyseparator", "VM_chr", "VM_chr2str", "VM_altstr_count", "VM_altstr_prepare", "VM_altstr_set", "VM_altstr_ins", "VM_buf_sort", "VM_buf_implode", "VM_bufstr_find", "VM_matchpattern", "VM_strstrofs", "VM_str2chr", "VM_strconv", "VM_strpad", "VM_digest_hex",
    "VM_uri_escape", "VM_uri_unescape", "VM_sprintf", "VM_strdecolorize", "VM_infoadd", "VM_infoget", "VM_strtolower",
];
const COMMON: [&str; 9] = ["InfoString_GetValue", "InfoString_SetValue", "InfoString_Print", "COM_ToLowerString", "COM_ToUpperString", "COM_ReadAndTokenizeLine", "COM_StringLengthNoColors", "COM_StringDecolorize", "base64_encode"];
/// other names both copies define
const HELPERS: [&str; 21] = [
    "VM_VarString", "num_tokens", "tokens", "tokens_startpos", "tokens_endpos", "tokenize_string", "stringbuffers_sortlength", "BufStr_Expand", "BufStr_Shrink", "BufStr_SortStringsUP", "BufStr_SortStringsDOWN", "detect_match_rule", "match_rule", "chrconv_number", "chrconv_punct", "chrchar_alpha", "base64", "base64_3to4", "VM_argv_start_index", "VM_argv_end_index", "VM_SetTokenIndex",
];

const MOCKS: &str = r#"
#undef snprintf
#undef vsnprintf
char vmstr_log[1 << 18];
int vmstr_loglen;
static void vmstr_put(const char *s, size_t n) { if (n > sizeof(vmstr_log) - vmstr_loglen) n = sizeof(vmstr_log) - vmstr_loglen; memcpy(vmstr_log + vmstr_loglen, s, n); vmstr_loglen += n; }
static void vmstr_printf(const char *f, ...) { static char b[1 << 17]; va_list a; va_start(a, f); int n = vsnprintf(b, sizeof(b), f, a); va_end(a); vmstr_put("<", 1); vmstr_put(b, n < (int)sizeof(b) ? n : (int)sizeof(b) - 1); vmstr_put(">", 1); }
#undef Con_Printf
#define Con_Printf vmstr_printf
#define Sys_Print(s, n) (vmstr_put("[", 1), vmstr_put(s, n), vmstr_put("]", 1))
#define VM_Warning(prog, ...) vmstr_printf(__VA_ARGS__)

// what the engine's own names stand for in the Rust; weak, other references may define them as well
__attribute__((weak)) int dpsnprintf(char *buffer, size_t buffersize, const char *format, ...);
__attribute__((weak)) int dpvsnprintf(char *buffer, size_t buffersize, const char *format, va_list args);
__attribute__((weak)) Uchar u8_tolower(Uchar ch);
__attribute__((weak)) Uchar u8_toupper(Uchar ch);
__attribute__((weak)) int matchpattern_with_separator(const char *in, const char *pattern, int caseinsensitive, const char *separators, qbool wildcard_least_one);
__attribute__((weak)) const char *PRVM_GetString(prvm_prog_t *prog, int num);

const char *vmstr_strings[64];
const char *PRVM_GetString(prvm_prog_t *prog, int num) { return vmstr_strings[num & 63]; }
static int vmstr_SetTempString(prvm_prog_t *prog, const char *s, size_t slen)
{
	char b[32];
	vmstr_put(b, snprintf(b, sizeof(b), "{%zd:", slen));
	if (slen >= VM_TEMPSTRING_MAXSIZE)
		return 0;
	vmstr_put(s, slen + 1);
	vmstr_put("}", 1);
	return 1000 + vmstr_loglen;
}
#define PRVM_SetTempString vmstr_SetTempString
prvm_stringbuffer_t vmstr_buffer;
#undef Mem_Alloc
#define Mem_Alloc(pool, size) calloc(1, size)
#undef Mem_Free
#define Mem_Free free
#define Mem_ExpandableArray_RecordAtIndex(array, i) ((i) == 7 ? &vmstr_buffer : NULL)
#define Crypto_Available() true
#define mdfour(out, in, n) vmstr_digest(out, in, n, 16)
#define sha256(out, in, n) vmstr_digest(out, in, n, 32)
static void vmstr_digest(unsigned char *out, const unsigned char *in, size_t n, int size) { unsigned h = 5381; for (size_t i = 0; i < n; i++) h = h * 33 + in[i]; for (int i = 0; i < size; i++) out[i] = (h = h * 1103515245 + 12345) >> 16; }
// the same function name and no line in the warnings of both copies
#undef dp_strlcpy
#undef dp_strlcat
#define dp_strlcpy(dst, src, dsize) dp__strlcpy(dst, src, dsize, "f", 0)
#define dp_strlcat(dst, src, dsize) dp__strlcat(dst, src, dsize, "f", 0)
#define dp__strlcpy vmstr_strlcpy
#define dp__strlcat vmstr_strlcat

static prvm_prog_t vmstr_prog;
int vmstr_globals[64];
"#;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let (common, info, utf8, vm, filematch) = (read("common.c"), read("com_infostring.c"), read("utf8lib.c"), read("prvm_cmds.c"), read("filematch.c"));
    let upto = |src: &str, a: &str, b: &str| span(src, a, b).strip_suffix(b).unwrap().to_string();
    let quiet = |s: String| s.replace("\"%s:%u: src string", "\"%s: src string").replace("func, line, (unsigned", "\"f\", (unsigned").replace("func, (unsigned", "\"f\", (unsigned");

    let mut body = info.split_once("#include \"darkplaces.h\"\n").unwrap().1.to_string();
    body += &quiet(upto(&common, "#ifdef XRS_RUST\n// xonotic-rs: under XRS_RUST the bodies of the string functions", "int COM_StringBeginsWith("));
    body += &function(&common, "int COM_ReadAndTokenizeLine(");
    body += &function(&common, "size_t\nCOM_StringLengthNoColors(");
    body += &function(&common, "size_t COM_StringDecolorize(");
    body += &upto(&common, "#ifndef XRS_RUST\nstatic const char base64[]", "size_t base64_encode(");
    body += &function(&common, "size_t base64_encode(");
    body += &upto(&vm, "#ifdef XRS_RUST\n// xonotic-rs: the text part of the string builtins", "// LadyHavoc: changed this");
    body += &function(&vm, "size_t VM_VarString(");
    body += &upto(&vm, "static int num_tokens = 0;", "#ifndef XRS_RUST\nvoid VM_tokenize (");
    body += &upto(&vm, "#ifndef XRS_RUST\nstatic size_t stringbuffers_sortlength;", "prvm_stringbuffer_t *BufStr_FindCreateReplace");
    body += &upto(&vm, "#define MATCH_AUTO", "/*\n========================\nVM_bufstr_find");
    body += &upto(&vm, "#ifndef XRS_RUST\nstatic int chrconv_number(", "// #224 string(");
    for f in VM.iter().chain(&["VM_argv_start_index", "VM_argv_end_index"]) {
        let sig = [format!("void {f}("), format!("void {f} (")].into_iter().find(|s| vm.contains(s)).unwrap();
        body += &function(&vm, &sig);
    }
    body += "#undef MATCH_AUTO\n#undef MATCH_WHOLE\n#undef MATCH_LEFT\n#undef MATCH_RIGHT\n#undef MATCH_MIDDLE\n#undef MATCH_PATTERN\n";
    body += "void VM_SetTokenIndex(int out[3], int i) { out[0] = num_tokens; out[1] = i < num_tokens ? tokens_startpos[i] : -1; out[2] = i < num_tokens ? tokens_endpos[i] : -1; }\n";

    let mut c = String::from("#include \"quakedef.h\"\n#include \"prvm_cmds.h\"\n#include \"mdfour.h\"\n#include \"utf8lib.h\"\n#include <ctype.h>\n");
    c += MOCKS;
    for f in ["int dpvsnprintf (", "int dpsnprintf ("] {
        c += &(function(&common, f) + "\n");
    }
    c += "#define va vmstr_va\n";
    c += &function(&common, "char *va(");
    for f in ["Uchar u8_toupper(Uchar ch)\n", "Uchar u8_tolower(Uchar ch)\n"] {
        c += &function(&utf8, f);
    }
    c += &function(&filematch, "int matchpattern_with_separator(");
    for f in ["size_t dp__strlcpy(", "size_t dp__strlcat("] {
        c += &quiet(function(&common, f));
    }
    // the original C calls the original UTF-8 functions (compiled in build.rs)
    let u8s = ["u8_strlen", "u8_strnlen", "u8_bytelen", "u8_byteofs", "u8_getchar_utf8_enabled", "u8_fromchar", "u8_encodech"];
    for n in u8s {
        c += &format!("extern __typeof__({n}) C_{n};\n#define {n} C_{n}\n");
    }
    c += "size_t C_xrs_u8_strnlen_colorcodes(const char *s, size_t n);\nsize_t C_xrs_u8_bytelen_colorcodes(const char *s, size_t n);\n#define u8_strnlen_colorcodes C_xrs_u8_strnlen_colorcodes\n#define u8_bytelen_colorcodes C_xrs_u8_bytelen_colorcodes\n#define u8_strpad vmstr_u8_strpad\n#define u8_strpad_colorcodes vmstr_u8_strpad_colorcodes\n";
    c += &function(&utf8, "size_t u8_strpad(");
    c += &function(&utf8, "size_t u8_strpad_colorcodes(");
    let names: Vec<&str> = VM.iter().chain(&COMMON).chain(&HELPERS).copied().collect();
    for side in ["C", "R"] {
        if side == "R" {
            for n in u8s {
                c += &format!("#undef {n}\n");
            }
            c += "#define XRS_RUST\n";
        }
        for n in &names {
            c += &format!("#undef {n}\n#define {n} {side}_{n}\n");
        }
        c += &body;
        for n in &names {
            c += &format!("#undef {n}\n");
        }
    }
    c += "static void (*const vmstr_table[2][64])(prvm_prog_t *) = {";
    for side in ["C", "R"] {
        c += "{";
        for f in VM {
            c += &format!("{side}_{f},");
        }
        c += "},\n";
    }
    c += "};\nvoid vmstr_call(int side, int which, int argc) { vmstr_prog.globals.ip = (prvm_int_t *)vmstr_globals; vmstr_prog.argc = argc; vmstr_loglen = 0; vmstr_table[side][which](&vmstr_prog); }\n\
          void vmstr_token(int side, int out[3], int i) { if (side) R_VM_SetTokenIndex(out, i); else C_VM_SetTokenIndex(out, i); }\n";
    compile_engine_c(engine, out, "xrs_c_vmstr", &c);
}
