// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/clents_diff.rs. All of com_ents*.c, cl_ents*.c, sv_ents*.c (but SV_WriteEntitiesToClient) and
// the entity functions of cl_main.c, cl_parse.c and prvm_cmds.c are compiled twice from the same source: as the
// original C (C_*), and with XRS_RUST (R_*), so the glue is tested too. Each side has a client, server and program of
// its own (`cl` is ents_cl[side]); the driver at the end gives both the same input and compares all that they leave.
// Engine functions they call are static copies of the real ones, or stubs that log their arguments.
//
// The original C is changed in a few places (`FIXES`) where it uses memory that isn't there, or that it hasn't set.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const STUBS: &str = r##"
#include <setjmp.h>
#include <time.h>
#include "quakedef.h"
#include "cl_collision.h"
#include "image.h"
#include "r_shadow.h"
#include "cl_particles.h"
#include "csprogs.h"
#include "palette.h"
#undef vsnprintf
#undef snprintf
#define dpvsnprintf vsnprintf

static int ents_side, ents_quiet; // which side runs
static jmp_buf ents_jump;
static struct { char *text; size_t len, max; } ents_log[2];
static void ents_logv(const char *fmt, va_list va)
{
	char b[8192]; size_t n; int s = ents_side;
	if (ents_quiet) return;
	vsnprintf(b, sizeof(b), fmt, va); n = strlen(b);
	if (ents_log[s].len + n + 1 > ents_log[s].max) { ents_log[s].max = (ents_log[s].max + n) * 2 + 4096; ents_log[s].text = realloc(ents_log[s].text, ents_log[s].max); }
	memcpy(ents_log[s].text + ents_log[s].len, b, n + 1); ents_log[s].len += n;
}
static void ents_print(const char *fmt, ...) { va_list va; va_start(va, fmt); ents_logv(fmt, va); va_end(va); }
static void ents_dprint(const char *fmt, ...) { va_list va; ents_print("D:"); va_start(va, fmt); ents_logv(fmt, va); va_end(va); }
static __attribute__((noreturn)) void ents_error(const char *fmt, ...) { va_list va; ents_print("ERROR:"); va_start(va, fmt); ents_logv(fmt, va); va_end(va); longjmp(ents_jump, 1); }
static void ents_logf(const char *what, const float *f, int n)
{
	int i; unsigned u;
	if (ents_quiet) return;
	ents_print(" %s", what);
	for (i = 0;i < n;i++) { memcpy(&u, f + i, 4); if (f[i] != f[i]) ents_print(" nan"); else ents_print(" %x", u); }
}
#define Con_Printf ents_print
#define Con_Print(s) ents_print("%s", s)
#define Con_DPrintf ents_dprint
#define Host_Error ents_error
#define Sys_Error ents_error

// an allocator that knows the sizes
static size_t ents_size(const void *p) { return p ? ((const size_t *)p)[-2] : 0; }
static void *ents_alloc(size_t size) { size_t *p; if (!size) return NULL; p = calloc(1, size + 16); p[0] = size; return p + 2; }
static void ents_free(void *p) { if (p) free((size_t *)p - 2); }
static void *ents_realloc(void *old, size_t size) { void *p = ents_alloc(size); if (p && old) memcpy(p, old, min(size, ents_size(old))); ents_free(old); return p; }
#undef Mem_Alloc
#undef Mem_Realloc
#undef Mem_Free
#define Mem_Alloc(pool, size) ents_alloc(size)
#define Mem_Realloc(pool, p, size) ents_realloc(p, size)
#define Mem_Free(p) ents_free(p)

static client_state_t ents_cl[2]; static client_static_t ents_cls[2]; static sizebuf_t ents_message[2];
static server_t ents_sv[2]; static server_static_t ents_svs[2]; static client_t *ents_host_client[2];
static prvm_prog_t ents_progs[2][PRVM_PROG_MAX]; static prvm_eval_t ents_badvalue;
#define ENTS_SIDE ents_side
#define cl ents_cl[ENTS_SIDE]
#define cls ents_cls[ENTS_SIDE]
#define cl_message ents_message[ENTS_SIDE]
#define sv ents_sv[ENTS_SIDE]
#define svs ents_svs[ENTS_SIDE]
#define host_client ents_host_client[ENTS_SIDE]
#define prvm_prog_list ents_progs[ENTS_SIDE]
#define prvm_badvalue ents_badvalue
static mempool_t *ents_pool;
#define sv_mempool ents_pool
#define gamemode ents_gamemode
#define palette_rgb ents_palette_rgb
#define palette_rgb_pantscolormap ents_palette_rgb_pantscolormap
#define palette_rgb_shirtcolormap ents_palette_rgb_shirtcolormap
static gamemode_t gamemode;
static unsigned char palette_rgb[256][3], palette_rgb_pantscolormap[16][3], palette_rgb_shirtcolormap[16][3];
#define r_refdef ents_refdef
static r_refdef_t r_refdef;
#define vec3_origin ents_vec3_origin
static const vec3_t vec3_origin = {0, 0, 0};
static const vec3_t muzzleflashorigin = {18, 0, 0};
static matrix4x4_t viewmodelmatrix_nobob, viewmodelmatrix_withbob;

static model_t ents_models[16]; static animscene_t ents_scenes[16][32];
#define CL_GetModelByIndex(i) (((i) > 0 && (i) < MAX_MODELS) ? cl.model_precache[i] : NULL)
#define SV_GetModelByIndex(i) (((i) > 0 && (i) < MAX_MODELS) ? sv.models[i] : NULL)
#define CL_NewFrameReceived(n) ents_print("frame %i\n", n)
#undef PRVM_GetString
#define PRVM_GetString(prog, n) ((n) == 1 ? "one" : "two")
#define va(b, n, ...) (snprintf(b, n, __VA_ARGS__), (b))

static unsigned ents_hash(unsigned a, unsigned b) { a = (a ^ b) * 16777619u; a ^= a >> 13; a *= 2654435761u; return a ^ a >> 16; }
// some tags don't exist
static int ents_tagmatrix(const model_t *model, const frameblend_t *blend, const skeleton_t *skeleton, int tag, matrix4x4_t *out)
{
	unsigned h = ents_hash(tag, (unsigned)blend->subframe * 7 + (skeleton != NULL)); int i, j;
	if (!ents_quiet) ents_print("tag %i %i %i %i\n", (int)(model - ents_models), blend->subframe, skeleton != NULL, tag);
	if (tag % 5 == 4) return 1;
	for (i = 0;i < 3;i++) for (j = 0;j < 4;j++) { h = ents_hash(h, i * 4 + j); out->m[i][j] = ((int)(h & 1023) - 512) * (j == 3 ? 0.1f : 0.002f); }
	out->m[3][0] = out->m[3][1] = out->m[3][2] = 0; out->m[3][3] = 1;
	return 0;
}
#define Mod_Alias_GetTagMatrix ents_tagmatrix
static void ents_trail(int effect, float count, const vec3_t omins, const vec3_t omaxs, const vec3_t vmins, const vec3_t vmaxs, entity_t *ent, int color, qbool light, qbool particles, float *a, float *b, float fade)
{
	ents_print("trail %i %i %i %i %i", effect, ent ? (int)ent->state_current.number : -1, color, light, particles);
	ents_logf("", &count, 1); ents_logf("", omins, 3); ents_logf("", omaxs, 3); ents_logf("", vmins, 3); ents_logf("", vmaxs, 3); ents_print("\n");
}
#define CL_ParticleTrail ents_trail
#define CL_EntityParticles(e) ents_print("particles %i\n", (e)->state_current.number)
#define CL_AddQWCTFFlagModel(e, s) ents_print("flag %i %i\n", (e)->state_current.number, s)
static trace_t ents_trace(const vec3_t a, const vec3_t b)
{
	trace_t t; memset(&t, 0, sizeof(t)); ents_logf("trace", a, 3); ents_logf("", b, 3); ents_print("\n");
	VectorLerp(a, 0.75f, b, t.endpos); return t;
}
#define CL_TraceLine(a, b, ...) ents_trace(a, b)
static void ents_light(rtlight_t *l, int s, matrix4x4_t *m, vec3_t color, int style, const char *cube, int shadow, vec_t corona, vec_t a, vec_t b, vec_t c, vec_t d, int flags)
{
	ents_print("light %i %s %i %f", style, cube ? cube : "", shadow, corona); ents_logf("", m->m[0], 16); ents_logf("", color, 3); ents_print("\n");
}
#define R_RTLight_Update ents_light
"##;

/// (file, the C, what the reference has instead): each of these reads or writes memory it shouldn't
const FIXES: &[(&str, &str, &str)] = &[
    // not a mistake: these two stay in C, and are quadratic with the numbers of damaged packets. For the test's sake
    ("com_ents4.c", "d->maxreferenceentities = (number + 15) & ~7;", "d->maxreferenceentities = (number + 15 + number / 2) & ~7;"),
    ("com_ents4.c", "d->currentcommit->maxentities += 8;", "d->currentcommit->maxentities += 8 + d->currentcommit->maxentities;"),
    // the state an update is read into when it is skipped: not initialized
    ("cl_ents4.c", "entity_state_t tempstate;", "entity_state_t tempstate = defaultstate;"),
    // bones of an unknown model: a second packet with more of them wrote past the first one's; -1 when truncated
    ("cl_ents5.c", "skeleton->model != model)\n\t\t\t{", "skeleton->model != model || !model)\n\t\t\t{\n\t\t\t\tnumbones = max(numbones, 0);"),
    // copied the array of pointers instead of the states
    (
        "sv_ents.c",
        "\tmemcpy(d->entitydata + n, entitydata, sizeof(entity_state_t) * e);\n\tif (numentities > e)\n\t\tmemcpy(d->entitydata, entitydata + e, sizeof(entity_state_t) * (numentities - e));\n",
        "\tfor (e = 0;e < numentities;e++)\n\t\td->entitydata[(n + e) % MAX_ENTITY_DATABASE] = *entitydata[e];\n",
    ),
    // looked at the pointer after the last
    ("sv_ents4.c", "s = states[i];\n\t\tif (s->number == n)", "s = i < numstates ? states[i] : NULL;\n\t\tif (s && s->number == n)"),
    // one short
    ("sv_ents5.c", "if (d->maxedicts < stateindex)", "if (d->maxedicts <= stateindex)"),
    // read past deltabits if the database is larger than that
    ("sv_ents5.c", "for(i = 0; i < d->maxedicts; ++i)\n\t{\n\t\tbits", "for(i = 0; i < d->maxedicts && i < MAX_EDICTS; ++i)\n\t{\n\t\tbits"),
    // slot 255 and baselines of entities that there is no room for yet
    ("cl_ents_qw.c", "\t// slide the current state into the previous\n", "\tif (enumber >= cl.max_entities)\n\t\tCL_ExpandEntities(enumber);\n\tent = cl.entities + enumber;\n\t// slide the current state into the previous\n"),
    ("cl_ents_qw.c", ": cl.entities[newnum].state_baseline;", ": newnum < cl.max_entities ? cl.entities[newnum].state_baseline : defaultstate;"),
    // frames that the model doesn't have
    (
        "cl_main.c",
        "if(e->render.model->animscenes[e->render.framegroupblend[0].frame].framecount > 1 || e->render.model->animscenes[e->render.framegroupblend[1].frame].framecount > 1)",
        "if(ents_multi(e->render.model, e->render.framegroupblend[0].frame) || ents_multi(e->render.model, e->render.framegroupblend[1].frame))",
    ),
    // an entity attached to itself multiplied its matrix in place
    ("cl_main.c", "Matrix4x4_Concat(&e->render.matrix, matrix, &matrix2);", "blendmatrix = *matrix;\n\t\tMatrix4x4_Concat(&e->render.matrix, &blendmatrix, &matrix2);"),
];

/// the text from the #ifndef XRS_RUST before `inside` to its #endif, with both versions
fn both(src: &str, inside: &str) -> String {
    let at = src.find(inside).unwrap_or_else(|| panic!("{inside} not found"));
    let start = src[..at].rfind("#ifndef XRS_RUST\n").unwrap();
    let mut depth = 0;
    let mut end = start;
    for line in src[start..].split_inclusive('\n') {
        end += line.len();
        depth += line.starts_with("#if") as i32 - line.starts_with("#endif") as i32;
        if depth == 0 {
            break;
        }
    }
    src[start..end].to_string()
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
    let fixed = |f: &str| {
        let mut s = read(f);
        for (_, from, to) in FIXES.iter().filter(|(file, ..)| *file == f) {
            assert_eq!(s.matches(from).count(), 1, "{from}");
            s = s.replace(from, to);
        }
        s
    };
    println!("cargo:rerun-if-changed=difftest/clents_driver.c");
    read("protocol.h");
    read("xrs_ents.h");
    let (common, msg, matrixlib, mathlib, protocol) = (read("common.c"), read("com_msg.c"), read("matrixlib.c"), read("mathlib.c"), read("protocol.c"));

    // what both sides use: the real code, as static functions of other names
    let mut shared = String::new();
    for f in ["void SZ_Clear (", "unsigned char *SZ_GetSpace (", "void SZ_Write ("] {
        shared += &function(&common, f);
    }
    shared += msg.split_once("#include \"quakedef.h\"\n").unwrap().1;
    shared += &function(&common, "float Com_CalcRoll (");
    shared += &span(&matrixlib, "const matrix4x4_t identitymatrix =", "};\n");
    for f in ["Concat (", "Invert_Simple (", "CreateFromQuakeEntity(", "FromOriginQuat(", "ToOrigin3Quat4Float(", "FromBonePose7s(", "ToBonePose7s(", "Transform (", "OriginFromMatrix (", "SetOrigin (", "Scale (", "Normalize ("] {
        shared += &function(&matrixlib, &format!("void Matrix4x4_{f}"));
    }
    shared += &function(&matrixlib, "double Matrix4x4_ScaleFromMatrix (");
    shared += &function(&mathlib, "void AngleVectors (");
    shared += &span(&mathlib, "void AnglesFromVectors (", "\n#endif\n}\n");
    shared += &span(&protocol, "entity_state_t defaultstate =", "};\n");
    let mut c = String::from(STUBS);
    let functions = defined(&shared);
    for n in functions.keys() {
        c += &format!("#undef {n}\n#define {n} ents_{n}\n");
    }
    c += "#define identitymatrix ents_identitymatrix\n#define defaultstate ents_defaultstate\n";
    for head in functions.values() {
        c += &format!("{head};\n");
    }
    c += &shared;
    c += "static int ents_multi(const model_t *m, int f) { return f >= 0 && f < m->numframes && m->animscenes[f].framecount > 1; }\n";
    // the engine's names, but variables of this file
    for v in ["developer_networkentities", "developer_extra", "r_lerpsprites", "r_lerpmodels", "cl_nettimesyncboundmode", "cl_lerpexcess", "cl_nolerp", "cl_itembobheight", "cl_itembobspeed", "cl_lerpanim_maxdelta_server", "cl_lerpanim_maxdelta_framegroups", "r_fullbright", "cl_noplayershadow", "cl_deathnoviewmodel", "cl_rollangle", "cl_rollspeed", "sv_sendentities_csqc_randomize_order", "collision_extendmovelength", "sv_cullentities_trace_prediction_time"] {
        c += &format!("#define {v} ents_{v}\nstatic cvar_t {v};\n");
    }

    // the port, both versions
    let (clmain, clparse, prvm, svents) = (fixed("cl_main.c"), read("cl_parse.c"), read("prvm_cmds.c"), fixed("sv_ents.c"));
    let mut body = read("com_ents.c") + &fixed("com_ents4.c");
    body += &function(&clmain, "void CL_ExpandEntities(int num)");
    let glue = clmain.find("#ifdef XRS_RUST\n// xonotic-rs: networked entities").unwrap();
    body += &clmain[glue..glue + clmain[glue..].find("#endif\n").unwrap() + 7];
    body += &both(&clparse, "void CL_MoveLerpEntityStates(");
    body += &both(&prvm, "void VM_FrameBlendFromFrameGroupBlend(");
    body += &both(&clmain, "void CL_UpdateRenderEntity(");
    body += &both(&clmain, "static float CL_LerpPoint(");
    body += &function(&clmain, "void CL_SetEntityColormapColors(");
    body += &both(&clmain, "static void CL_UpdateNetworkEntity(");
    for f in ["CL_UpdateNetworkEntityTrail(entity_t *e)\n", "CL_UpdateViewModel(void)\n", "CL_LinkNetworkEntity(entity_t *e)\n"] {
        body += &function(&clmain, &format!("static void {f}"));
    }
    body += &both(&clmain, "static void CL_LerpPlayer(");
    for f in ["cl_ents.c", "cl_ents4.c", "cl_ents5.c", "cl_ents_nq.c", "cl_ents_qw.c"] {
        body += &fixed(f);
        body += "\n";
    }
    body += &svents[..svents.find("void SV_WriteEntitiesToClient(").unwrap()];
    for f in ["sv_ents4.c", "sv_ents5.c", "sv_ents_csqc.c", "sv_ents_nq.c"] {
        body += &fixed(f);
    }
    let functions = defined(&body);
    for (side, def) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        c += &format!("#undef XRS_RUST\n{def}#undef ENTS_SIDE\n#define ENTS_SIDE {}\n", (side == "R") as i32);
        // the Rust calls these by their names
        let names: Vec<_> = functions.iter().filter(|(n, _)| !n.starts_with("xrs_") && !(side == "R" && (*n == "EntityFrame4_GetReferenceEntity" || *n == "EntityFrame4_AddCommitEntity"))).collect();
        for (n, _) in &names {
            c += &format!("#define {n} {side}_{n}\n");
        }
        // (the glue's own two helpers have types that only the Rust side includes)
        for (_, head) in names.iter().filter(|(n, _)| !n.ends_with("_Setup")) {
            c += &format!("{head};\n");
        }
        c += &body;
        for (n, _) in &names {
            c += &format!("#undef {n}\n");
        }
    }
    c += "#undef ENTS_SIDE\n#define ENTS_SIDE ents_side\n";
    c += include_str!("clents_driver.c");
    compile_engine_c(engine, out, "xrs_c_clents", &c);
}
