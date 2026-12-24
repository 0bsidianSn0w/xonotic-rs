// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/vmcmds_diff.rs. The parts of prvm_cmds.c and svvm_cmds.c that have a port are compiled twice
// from the same source: as the original C (vmc_C_*) and with XRS_RUST (vmc_R_*), so the glue and its tables of engine functions
// are tested too. Each side has a program of its own (`vmc_progs[side]`) with real strings, tempstrings, string buffers
// and open files. What the C calls is the original C again (strings, tokenizers, files, animation, tags), or logs its
// arguments. The driver at the end (vmcmds_driver.c) gives both the same input and compares all that they leave.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const STUBS: &str = r##"
#include <setjmp.h>
#include <time.h>
#include <unistd.h>
#include <limits.h>
#include <sys/syscall.h>
#include "quakedef.h"
#include "prvm_cmds.h"
#include "utf8lib.h"
#undef vsnprintf
#undef snprintf
#undef strcpy

#define PRVM_KNOWNSTRINGBASE 0x40000000
static int vmc_side, vmc_quiet; // which side runs
static jmp_buf vmc_jump;
static struct { char text[1 << 20]; size_t len; } vmc_log[2];
static void vmc_logv(const char *fmt, va_list va)
{
	int n, s = vmc_side; size_t room = sizeof(vmc_log[s].text) - vmc_log[s].len;
	if (vmc_quiet) return;
	n = vsnprintf(vmc_log[s].text + vmc_log[s].len, room, fmt, va);
	if (n > 0) vmc_log[s].len += (size_t)n < room ? (size_t)n : room - 1;
}
static void vmc_print(const char *fmt, ...) { va_list va; va_start(va, fmt); vmc_logv(fmt, va); va_end(va); }
static void vmc_dprint(const char *fmt, ...) { va_list va; vmc_print("D:"); va_start(va, fmt); vmc_logv(fmt, va); va_end(va); }
static void vmc_warning(prvm_prog_t *prog, const char *fmt, ...) { va_list va; vmc_print("warning %s %i:", prog->name, (int)prog->argc); va_start(va, fmt); vmc_logv(fmt, va); va_end(va); }
static void vmc_error(const char *fmt, ...) { va_list va; vmc_print("error:"); va_start(va, fmt); vmc_logv(fmt, va); va_end(va); longjmp(vmc_jump, 1); }
#define Con_Printf vmc_print
#define Con_DPrintf vmc_dprint
#define VM_Warning vmc_warning
static unsigned vmc_edict_error(prvm_prog_t *prog, unsigned n, const char *file, int line) { vmc_error("bad edict %u\n", n); return 0; }
#define PRVM_EDICT_NUM_ERROR vmc_edict_error

// memory: zeroed, counted, with a guard behind it
static long vmc_blocks[2], vmc_bytes[2];
static void *vmc_alloc(mempool_t *pool, void *old, size_t size, size_t align, const char *file, int line)
{
	size_t *b; if (!size) return NULL; if (old) abort();
	b = calloc(1, size + 32); b[0] = size; b[1] = 0x1234567; memset((char *)b + 16 + size, 0xA5, 8); vmc_blocks[vmc_side]++; vmc_bytes[vmc_side] += size;
	return b + 2;
}
static void vmc_free(void *p, const char *file, int line)
{
	size_t *b = (size_t *)p - 2; int i;
	if (b[1] != 0x1234567) abort();
	for (i = 0;i < 8;i++) if (((unsigned char *)p)[b[0] + i] != 0xA5) abort();
	b[1] = 0; vmc_blocks[vmc_side]--; vmc_bytes[vmc_side] -= b[0]; free(b);
}
#define _Mem_Alloc vmc_alloc
#define _Mem_Free vmc_free
#undef Mem_Alloc
#undef Mem_Free
#define Mem_Alloc(pool, size) vmc_alloc(pool, NULL, size, 16, "", 0)
#define Mem_Free(p) vmc_free(p, "", 0)

static server_t vmc_sv; static cvar_state_t vmc_cvars; static cmd_state_t vmc_cmd;
static prvm_prog_t vmc_progs[2][PRVM_PROG_MAX];
#define SIDE vmc_side
#define sv vmc_sv
#define prvm_prog_list vmc_progs[SIDE]

static int vmc_num_tokens[2], vmc_tokens[2][VM_TEMPSTRING_MAXSIZE / 2], vmc_startpos[2][VM_TEMPSTRING_MAXSIZE / 2], vmc_endpos[2][VM_TEMPSTRING_MAXSIZE / 2];
static char vmc_tokenize_string[2][VM_TEMPSTRING_MAXSIZE], vmc_com_token[2][MAX_INPUTLINE]; static unsigned vmc_com_token_len[2];
#define num_tokens vmc_num_tokens[SIDE]
#define tokens vmc_tokens[SIDE]
#define tokens_startpos vmc_startpos[SIDE]
#define tokens_endpos vmc_endpos[SIDE]
#define tokenize_string vmc_tokenize_string[SIDE]
#define com_token vmc_com_token[SIDE]
#define com_token_len vmc_com_token_len[SIDE]

#undef va
static const char *vmc_va(char *buf, size_t size, const char *fmt, ...) { va_list a; va_start(a, fmt); vsnprintf(buf, size, fmt, a); va_end(a); return buf; }
#define va vmc_va
static void vmc_truncated(const char *func, size_t size, const char *dst) { vmc_print("%s: truncated to %i\n", !strncmp(func, "vmc_", 4) ? func + 6 : func, (int)size); }
static size_t vmc_strlcpy(char *dst, const char *src, size_t size, const char *func, unsigned line)
{
	size_t n = strnlen(src, size), cut = n == size;
	if (cut) n = size - 1;
	memcpy(dst, src, n); dst[n] = 0; if (cut) vmc_truncated(func, size, dst); return n;
}
#define dp__strlcpy vmc_strlcpy
#define xrs_vmstr_truncated vmc_truncated

static cvar_t *vmc_findvar(cvar_state_t *cvars, const char *name, unsigned flags)
{
	cvar_t *v; for (v = cvars->vars;v;v = v->next) if (!strcmp(v->name, name)) return v->flags & flags ? v : NULL;
	return NULL;
}
#define Cvar_FindVar vmc_findvar

// files: with the original functions of fs.c (difftest/fsys.rs)
qfile_t *C_FS_FileFromData(const unsigned char *data, const size_t size, qbool quiet);
qfile_t *C_FS_SysOpen(const char *filepath, const char *mode, qbool nonblocking);
int C_FS_Getc(qfile_t *file); int C_FS_UnGetc(qfile_t *file, unsigned char c); int C_FS_Close(qfile_t *file);
#define FS_Getc C_FS_Getc
#define FS_UnGetc C_FS_UnGetc
static int vmc_open[2];
static qfile_t *vmc_openfile(const char *name, qbool quiet);
static int vmc_close(qfile_t *f) { vmc_open[vmc_side]--; return C_FS_Close(f); }
#define FS_OpenVirtualFile vmc_openfile
#define FS_Close vmc_close
int C_matchpattern_with_separator(const char *in, const char *pattern, int caseinsensitive, const char *separators, qbool wildcard_least_one);
#define matchpattern_with_separator C_matchpattern_with_separator
size_t C_u8_strlen(const char *s);
#define u8_strlen C_u8_strlen

// an edict is in the box if its number says so
static unsigned vmc_hash(unsigned a, unsigned b) { a = (a ^ b) * 16777619u; a ^= a >> 13; a *= 2654435761u; return a ^ a >> 16; }
static unsigned vmc_boxseed;
static int vmc_entitiesinbox(const float *mins, const float *maxs, int max, prvm_edict_t **list)
{
	prvm_prog_t *prog = SVVM_prog; int i, n = 0;
	for (i = 0;i < 3;i++) vmc_print("box %08x %08x\n", *(int *)&mins[i], *(int *)&maxs[i]);
	for (i = 1;i < prog->num_edicts;i++) if (!prog->edicts[i].free && vmc_hash(vmc_boxseed, i) % 3) list[n++] = prog->edicts + i;
	return n;
}
#define SV_EntitiesInBox vmc_entitiesinbox

static prvm_eval_t vmc_badvalue;
#define prvm_badvalue vmc_badvalue
static gamemode_t vmc_gamemode;
#define gamemode vmc_gamemode
static int vmc_model_vertices[2][PRVM_PROG_MAX]; // see FIXES
static customstat_t vm_customstats[MAX_CL_STATS]; static int vm_customstats_last;
"##;

/// (the C, how often, what the reference has instead): each of these uses memory that isn't there
const FIXES: &[(&str, usize, &str)] = &[
    // a field that is past the end: nothing is found, or can't be linked
    ("\tfor (e++ ; e < prog->num_edicts ; e++)\n", 3, "\tif ((unsigned)f >= (unsigned)prog->entityfields) { VM_RETURN_EDICT(prog->edicts); return; }\n\tfor (e++ ; e < prog->num_edicts ; e++)\n"),
    ("\tent = PRVM_NEXT_EDICT(prog->edicts);\n", 3, "\tif ((unsigned)f >= (unsigned)prog->entityfields) { VM_RETURN_EDICT(prog->edicts); return; }\n\tent = PRVM_NEXT_EDICT(prog->edicts);\n"),
    ("chainfield < 0)\n", 5, "chainfield < 0 || chainfield >= prog->entityfields)\n"),
    // an edict that was never animated has no skeleton to compare with
    ("skeleton->model->num_bones == ed->", 1, "ed->priv.server->skeleton.model && skeleton->model->num_bones == ed->"),
    // the vertices of another model, which may have fewer
    ("\t\tanimatemodel_cache->data_normal3f = model->surfmesh.data_normal3f;\n", 1, "\t\tanimatemodel_cache->data_normal3f = model->surfmesh.data_normal3f; vmc_model_vertices[SIDE][prog - prvm_prog_list] = model->surfmesh.num_vertices;\n"),
    ("\tif(!need)\n\t\treturn;\n", 1, "\tif(!need && vmc_model_vertices[SIDE][prog - prvm_prog_list] >= model->surfmesh.num_vertices) return;\n\tif(!need) goto same;\n"),
    ("\tanimatemodel_cache->data_vertex3f = animatemodel_cache->buf_vertex3f;\n", 1, "\tvmc_model_vertices[SIDE][prog - prvm_prog_list] = INT_MAX;\nsame:\n\tanimatemodel_cache->data_vertex3f = animatemodel_cache->buf_vertex3f;\n"),
    ("\tanimatemodel_cache->data_normal3f = animatemodel_cache->buf_normal3f;\n", 1, "\tanimatemodel_cache->data_normal3f = animatemodel_cache->buf_normal3f;\n\tif(!need) return;\n"),
    // models without vertices, or some attribute
    ("\tanimatemodel(prog, model, ed);\n\tapplytransform_forward(", 1, "\tanimatemodel(prog, model, ed);\n\tif (!prog->animatemodel_cache->data_vertex3f) return;\n\tapplytransform_forward("),
    ("\tswitch( attributetype ) {\n", 1, "\t{ struct animatemodel_cache *a = prog->animatemodel_cache; const float *d[7] = {a->data_vertex3f, a->data_svector3f, a->data_tvector3f, a->data_normal3f, model->surfmesh.data_texcoordtexture2f, model->surfmesh.data_texcoordlightmap2f, model->surfmesh.data_lightmapcolor4f};\n\tif (attributetype >= 0 && attributetype < 7 && !d[attributetype]) return; }\n\tswitch( attributetype ) {\n"),
    ("\tVectorCopy(p, out);\n\tfor (i = 0, e =", 1, "\tVectorCopy(p, out);\n\tif (!prog->animatemodel_cache->data_vertex3f) return;\n\tfor (i = 0, e ="),
    ("\tTriangleNormal((prog->", 1, "\tif (!prog->animatemodel_cache->data_vertex3f || surface->num_firstvertex + 3 > model->surfmesh.num_vertices) return;\n\tTriangleNormal((prog->"),
    // skel_build without a model
    ("\tfirstbone = max(0, firstbone);\n\tlastbone = min(lastbone, model->num_bones - 1);\n", 1, "\tif (!model) return;\n\tfirstbone = max(0, firstbone);\n\tlastbone = min(lastbone, model->num_bones - 1);\n"),
];

/// the ported parts of a file: from #ifdef or #ifndef XRS_RUST, not within a function, to `#endif // XRS_RUST`
fn ported(src: &str) -> String {
    let (mut out, mut block, mut depth) = (String::new(), String::new(), 0);
    for line in src.split_inclusive('\n') {
        if line.starts_with("#if") {
            if depth == 0 {
                block.clear();
            }
            depth += 1;
        }
        if !line.starts_with("#include") {
            block += line;
        }
        if line.starts_with("#endif") {
            depth -= 1;
            if depth == 0 && line.starts_with("#endif // XRS_RUST") {
                out += &block;
            }
        }
    }
    out
}

/// the functions that `src` defines: name and head
fn defined(src: &str) -> std::collections::BTreeMap<String, String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut names = std::collections::BTreeMap::new();
    for w in lines.windows(2) {
        if w[1].starts_with('{') && w[0].contains('(') && w[0].starts_with(|c: char| c.is_ascii_alphabetic()) {
            let head = w[0].split('(').next().unwrap().trim_end();
            names.insert(head.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap().to_string(), w[0].to_string());
        }
    }
    names
}

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    println!("cargo:rerun-if-changed=difftest/vmcmds_driver.c");
    for f in ["xrs_vmcmds.h", "xrs_svvm.h", "prvm_cmds.h", "progsvm.h"] {
        read(f);
    }
    let (matrixlib, common, alias, zone, cvar, edict) = (read("matrixlib.c"), read("common.c"), read("model_alias.c"), read("zone.c"), read("cvar.c"), read("prvm_edict.c"));
    let (cmds, svvm, phys, svmain) = (read("prvm_cmds.c"), read("svvm_cmds.c"), read("sv_phys.c"), read("sv_main.c"));

    // what both sides use: the real C, as functions of other names
    let mut shared = span(&matrixlib, "const matrix4x4_t identitymatrix =", "};\n");
    for f in [
        "Copy (", "CreateIdentity (", "Clear (", "Concat (", "Transform (", "Transform3x3 (", "TransformPositivePlane(", "CreateFromQuakeEntity(", "Invert_Simple (", "FromVectors(", "ToVectors(", "OriginFromMatrix (", "FromBonePose7s(", "Accumulate (", "Normalize3 (",
        "Interpolate (", "FromArray12FloatGL(", "FromOriginQuat(",
    ] {
        shared += &function(&matrixlib, &format!("void Matrix4x4_{f}"));
    }
    shared += &function(&matrixlib, "int Matrix4x4_Invert_Full (");
    for f in ["Mod_Alias_GetTagMatrix(", "Mod_Alias_GetExtendedTagInfoForIndex("] {
        shared += &function(&alias, &format!("int {f}"));
    }
    shared += &function(&svmain, "model_t *SV_GetModelByIndex(");
    shared += &function(&svmain, "model_t *SV_GetModelFromEdict(");
    shared += &function(&phys, "int SV_GetPitchSign(");
    for f in ["VM_GenerateFrameGroupBlend(", "VM_FrameBlendFromFrameGroupBlend(", "VM_RemoveEdictSkeleton(", "VM_UpdateEdictSkeleton("] {
        shared += &function(&cmds, &format!("void {f}"));
    }
    shared += &function(&edict, "const char *PRVM_GetString(");
    shared += "static int PRVM_SetEngineString(prvm_prog_t *prog, const char *s)\n{\n\treturn prog->stringssize + (s - (char *)prog->tempstringsbuf.data);\n}\n";
    shared += &function(&edict, "int PRVM_SetTempString(");
    shared += &function(&zone, "void *Mem_ExpandableArray_RecordAtIndex(");
    for f in ["float Cvar_VariableValueOr(", "float Cvar_VariableValue(", "const char *Cvar_VariableStringOr(", "const char *Cvar_VariableString(", "const char *Cvar_VariableDefString(", "const char *Cvar_VariableDescription("] {
        shared += &function(&cvar, f);
    }
    // (a quoted string that ends in a backslash: the C reads on behind the end of the text, see src/msg/token.rs)
    let tokenize = function(&common, "qbool COM_ParseToken_VM_Tokenize(");
    let escape = "\t\t\t\tdata++;\n\t\t\t\tc = *data;\n";
    assert_eq!(tokenize.matches(escape).count(), 1);
    shared += &tokenize.replace(escape, &format!("{escape}\t\t\t\tif (!c) break;\n"));
    shared += &function(&common, "qbool COM_ParseToken_Console(");
    shared += &function(&cmds, "void VM_CheckEmptyString(");
    shared += &function(&cmds, "static void BufStr_Expand(");
    shared += &function(&cmds, "static void BufStr_Shrink(");
    shared += &function(&cmds, "void BufStr_Set(");
    shared += "static model_t *CL_GetModelFromEdict(prvm_edict_t *ed)\n{\n\treturn SV_GetModelFromEdict(ed);\n}\n";
    shared += "static void CL_GetEntityMatrix(prvm_prog_t *prog, prvm_edict_t *ent, matrix4x4_t *out, qbool viewmatrix)\n{\n\tMatrix4x4_CreateFromQuakeEntity(out, PRVM_clientedictvector(ent, origin)[0], 1, 2, 3, PRVM_clientedictvector(ent, angles)[1], 5, 0.5f);\n}\n";
    shared += &function(&cmds, "static model_t *getmodel(");
    shared += &function(&cmds, "static msurface_t *getsurface(");

    let mut c = STUBS.replace("static customstat_t vm_customstats", &format!("{}\nstatic customstat_t vm_customstats", span(&svvm, "typedef struct\n{\n\tunsigned char\ttype;", "}customstat_t;")));
    let functions = defined(&shared);
    for n in functions.keys() {
        c += &format!("#undef {n}\n#define {n} vmc_{n}\n");
    }
    c += "#define identitymatrix vmc_identitymatrix\nstatic const char *vmc_null_string = \"\";\n#define cvar_null_string vmc_null_string\n";
    // the engine's names, but variables of this file
    for v in [
        "r_lerpsprites", "r_lerpmodels", "developer_extra", "developer_insane", "prvm_stringdebug", "sv_gameplayfix_blowupfallenzombies", "sv_gameplayfix_findradiusdistancetobox", "mod_alias_supporttagscale", "cl_viewmodel_scale",
    ] {
        c += &format!("#define {v} vmc_{v}\nstatic cvar_t {v};\n");
    }
    for head in functions.values() {
        c += &format!("{head};\n");
    }
    c += &shared;
    c += &span(&cmds, "struct animatemodel_cache\n{", "};\n");

    // the port, both versions
    let mut body = ported(&cmds) + &ported(&svvm);
    for (from, times, to) in FIXES {
        assert_eq!(body.matches(from).count(), *times, "{from}");
        body = body.replace(from, to);
    }
    let functions = defined(&body);
    let not = ["VM_VarString", "VM_OpenDataFile", "VM_SV_UpdateCustomStats"];
    let builtins: Vec<_> = functions.keys().filter(|n| n.starts_with("VM_") && !not.contains(&n.as_str())).collect();
    for (side, def) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        c += &format!("#undef XRS_RUST\n{def}#undef SIDE\n#define SIDE {}\n", (side == "R") as i32);
        for (n, head) in &functions {
            c += &format!("#undef {n}\n#define {n} vmc_{side}_{n}\n{head};\n");
        }
        if side == "R" {
            // (its names for the builtins replace these)
            c += "#include \"xrs_vmcmds.h\"\n#include \"xrs_svvm.h\"\n";
        }
        c += &body;
        c += &format!("static const prvm_builtin_t vmc_{side}_table[] = {{{}}};\n", builtins.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", "));
        c += &format!("static size_t vmc_{side}_varstring(prvm_prog_t *prog, int first, char *out, size_t outsize) {{ return VM_VarString(prog, first, out, outsize); }}\n");
        for n in functions.keys() {
            c += &format!("#undef {n}\n");
        }
    }
    c += "#undef SIDE\n#define SIDE vmc_side\nstatic const char *const vmc_names[] = {";
    for n in &builtins {
        c += &format!("\"{}\", ", &n[3..]);
    }
    c += "};\n";
    c += include_str!("vmcmds_driver.c");
    compile_engine_c(engine, out, "xrs_c_vmcmds", &c);
}
