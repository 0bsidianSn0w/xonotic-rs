// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/fsys_diff.rs: the original functions of fs.c and filematch.c (their #ifndef XRS_RUST side)
// with the prefix C_, and unchanged the calls the Rust makes back into fs.c. Both sides allocate through the same
// counting allocator and print into the log of the collision reference (difftest in build.rs).
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let fs = read("fs.c");
    let filematch = read("filematch.c");
    let common = read("common.c");
    let msg = read("com_msg.c");
    read("fs.h");
    read("filematch.h");
    println!("cargo:rustc-link-lib=z");

    let mut c = String::from(
        "#include <limits.h>\n#include <fcntl.h>\n#include <sys/stat.h>\n#include <unistd.h>\n#include <dirent.h>\n\
         #include \"quakedef.h\"\n#include \"fs.h\"\n#undef snprintf\n#undef vsnprintf\n#undef inline\n\
         #define LINK_TO_ZLIB\n#define dpsnprintf snprintf\n#define Sys_CheckParm(x) 0\n#ifndef O_BINARY\n#define O_BINARY 0\n#endif\n\
         #define WPATHDEF(var) ;\n\
         // allocations of both sides, counted: a test can see that both free the same\n\
         long C_fsys_live;\n\
         static void *fsys_alloc(size_t n) { if (!n) return NULL; C_fsys_live++; return calloc(1, n); }\n\
         static void fsys_free(void *p) { if (p) { C_fsys_live--; free(p); } }\n\
         #undef Mem_Alloc\n#undef Mem_Free\n#undef Mem_strdup\n\
         #define Mem_Alloc(pool, size) fsys_alloc(size)\n#define Mem_Free(p) fsys_free(p)\n\
         static char *fsys_strdup(const char *s) { size_t n = strlen(s) + 1; return memcpy(fsys_alloc(n), s, n); }\n\
         #define Mem_strdup(pool, s) fsys_strdup(s)\n\
         cvar_t C_fsys_developer, C_fsys_mark_deletions;\n\
         void C_fsys_set(int developer, int mark) { C_fsys_developer.integer = developer; C_fsys_mark_deletions.integer = mark; }\n\
         #define developer_extra C_fsys_developer\n#define developer_loading C_fsys_developer\n\
         #define fs_empty_files_in_pack_mark_deletions C_fsys_mark_deletions\n",
    );
    // every function of these files gets the prefix, except those the Rust calls
    let mut body = String::new();
    for f in ["int BuffBigLong (", "int BuffLittleLong (", "short BuffLittleShort ("] {
        body += &format!("static {}", function(&msg, f));
    }
    for f in ["char *dp_ustr2stp(char *dst", "size_t dp__strlcpy(char *dst", "size_t dp__strlcat(char *dst"] {
        body += &format!("static {}", function(&common, f));
    }
    body += &span(&fs, "#if USE_RWOPS\n# include <SDL.h>\ntypedef", "#define FILEDESC_WRITE WriteAll\n");
    body += &span(&fs, "// Magic numbers of a ZIP file", "} searchpath_t;\n");
    body += "#define MAX_FILES_IN_PACK 65536\nsearchpath_t *fs_searchpaths;\n";
    body += &span(&fs, "#define qz_inflateInit2(strm, windowBits)", "sizeof(z_stream))\n");
    body += "// A stream that has ended and gives nothing more makes FS_Read loop for ever: note that and stop it\n\
             int fsys_hang;\n\
             static int fsys_inflate(z_stream *s, int flush) { unsigned i = s->avail_in, o = s->avail_out; int r = inflate(s, flush);\n\
               if (r == Z_STREAM_END && i == s->avail_in && o == s->avail_out) { fsys_hang = 1; return Z_DATA_ERROR; } return r; }\n\
             #undef qz_inflate\n#define qz_inflate fsys_inflate\n";
    for f in ["int matchpattern_with_separator(const char *in, const char *pattern, int caseinsensitive, const char *separators, qbool wildcard_least_one)\n{\n\tint c1", "void stringlistinit("] {
        body += &function(&filematch, f);
    }
    // the first of each is the one that calls the Rust: take them from the original block
    let original = &filematch[filematch.find("#else\nint matchpattern(").unwrap()..];
    body += &function(original, "int matchpattern(");
    let original = &filematch[filematch.find("#else\nvoid stringlistfreecontents(").unwrap()..];
    for f in ["void stringlistfreecontents(", "void stringlistappend(", "static int stringlistsort_cmp(", "void stringlistsort(", "static void adddirentry("] {
        body += &function(original, f);
    }
    let i = filematch.find("#else\nvoid listdirectory(").unwrap();
    body += &function(&filematch[i..], "void listdirectory(");
    body += &function(&fs, "int FS_SysFileType (const char *path)\n{");
    body += &function(&fs, "qbool FS_SysFileExists (const char *path)\n{");
    body += &function(&fs, "void FS_Purge (qfile_t* file)\n{");
    body += &function(&fs, "static packfile_t* FS_AddFileToPack (const char* name, pack_t* pack,\n\t\t\t\t\t\t\t\t\t fs_offset_t");
    for f in [
        "static filedesc_t FS_SysOpenFiledesc(const char *filepath, const char *mode, qbool nonblocking)\n{",
        "static qbool PK3_GetEndOfCentralDir (",
        "static int PK3_BuildFileList (",
        "static pack_t *FS_LoadPackPK3FromFD (",
        "static pack_t *FS_LoadPackPK3 (",
        "static qbool PK3_GetTrueFileOffset (",
        "static pack_t *FS_LoadPackPAK (",
        "const char *FS_FileExtension (",
        "const char *FS_FileWithoutPath (",
        "qfile_t* FS_SysOpen (",
        "static qfile_t *FS_OpenPackedFile (",
        "int FS_CheckNastyPath (",
        "static searchpath_t *FS_FindFile (const char *name, int *index, const char **canonicalname, qbool quiet)\n{",
        "qfile_t* FS_FileFromData (",
        "int FS_Close (",
        "fs_offset_t FS_Read (",
        "int FS_Getc (",
        "int FS_UnGetc (",
        "int FS_Seek (",
        "void FS_StripExtension (",
        "void FS_DefaultExtension (",
        "fssearch_t *FS_Search(",
        "qbool FS_IsRegisteredQuakePack(",
    ] {
        body += &function(&fs, f);
    }
    // static ones the test calls
    for f in ["pack_t *FS_LoadPackPK3 (", "pack_t *FS_LoadPackPAK (", "qfile_t *FS_OpenPackedFile (", "qbool PK3_GetTrueFileOffset (", "searchpath_t *FS_FindFile ("] {
        body = body.replace(&format!("\nstatic {f}"), &format!("\n{f}"));
    }
    let shared = ["FS_SysFileExists", "FS_SysFileType", "listdirectory", "FS_FILETYPE_NONE", "FS_FILETYPE_FILE", "FS_FILETYPE_DIRECTORY"];
    for n in body.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).collect::<std::collections::BTreeSet<_>>() {
        let ported = ["FS_", "PK3_", "Buff", "stringlist", "matchpattern", "dp__strlc", "dp_ustr2stp", "fs_searchpaths", "fsys_hang"].iter().any(|p| n.starts_with(p));
        if ported && !shared.contains(&n) && !n.starts_with("stringlist_") {
            c += &format!("#undef {n}\n#define {n} C_{n}\n");
        }
    }
    c += &body;
    c += "#undef qz_inflate\n#define qz_inflate inflate\n";
    c += &span(&fs, "// what the Rust calls back\n", "#endif // XRS_RUST\n").replace("#endif // XRS_RUST\n", "");
    c += "long C_fsys_deflate(const unsigned char *in, size_t n, unsigned char *out, size_t max) {\n\
            z_stream s; memset(&s, 0, sizeof(s)); deflateInit2(&s, 6, Z_DEFLATED, -MAX_WBITS, 8, 0);\n\
            s.next_in = (unsigned char *)in; s.avail_in = n; s.next_out = out; s.avail_out = max; deflate(&s, Z_FINISH); n = s.total_out; deflateEnd(&s); return n; }\n";
    compile_engine_c(engine, out, "xrs_c_fsys", &c);
}
