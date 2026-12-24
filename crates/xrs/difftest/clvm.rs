// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/clvm_diff.rs. The parts of clvm_cmds.c and csprogs.c that have a port are compiled twice from
// the same source: as the original C (C_*) and with XRS_RUST (R_*), so the glue and its table of engine functions are
// tested too. Each side has a client, program and scene of its own (`cl` is clvm_cl[side]). The engine functions they
// call are the real C ones where those do something to the state (animation, tags, meshes), or stubs that log their
// arguments. The driver at the end (clvm_driver.c) gives both the same input and compares all that they leave.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const STUBS: &str = r##"
#include <setjmp.h>
#include <time.h>
#include "quakedef.h"
#include "prvm_cmds.h"
#include "csprogs.h"
#include "cl_collision.h"
#include "cl_particles.h"
#include "r_shadow.h"
#include "image.h"
#include "palette.h"
#include "mod_skeletal_animatevertices_generic.h"
#undef vsnprintf
#undef snprintf
#undef strcpy
#define VM_PREFETCH(p) __builtin_prefetch(p)

static int clvm_side, clvm_quiet; // which side runs
static jmp_buf clvm_jump;
static struct { char text[1 << 20]; size_t len; } clvm_log[2];
static void clvm_logv(const char *fmt, va_list va)
{
	int n, s = clvm_side; size_t room = sizeof(clvm_log[s].text) - clvm_log[s].len;
	if (clvm_quiet) return;
	n = vsnprintf(clvm_log[s].text + clvm_log[s].len, room, fmt, va);
	if (n > 0) clvm_log[s].len += (size_t)n < room ? (size_t)n : room - 1;
}
static void clvm_print(const char *fmt, ...) { va_list va; va_start(va, fmt); clvm_logv(fmt, va); va_end(va); }
static void clvm_dprint(const char *fmt, ...) { va_list va; clvm_print("D:"); va_start(va, fmt); clvm_logv(fmt, va); va_end(va); }
static void clvm_warning(prvm_prog_t *prog, const char *fmt, ...) { va_list va; clvm_print("warning %i:", (int)(prog->argc)); va_start(va, fmt); clvm_logv(fmt, va); va_end(va); }
static void clvm_error(const char *fmt, ...) { va_list va; clvm_print("error:"); va_start(va, fmt); clvm_logv(fmt, va); va_end(va); longjmp(clvm_jump, 1); }
// floats by their bits, any NaN is the same
static void clvm_floats(const char *what, const float *f, int n)
{
	int i, b;
	if (clvm_quiet) return;
	clvm_print("%s", what);
	for (i = 0;i < n;i++) { memcpy(&b, f + i, 4); clvm_print(" %08x", f[i] != f[i] ? 0x7fc00000 : b); }
	clvm_print("\n");
}
#define Con_Printf clvm_print
#define Con_DPrintf clvm_dprint
#define VM_Warning clvm_warning
#define Host_Error clvm_error

static void *clvm_realloc(void *old, size_t size)
{
	char *b = calloc(1, size + 80); *(size_t *)b = size;
	if (old) { size_t o = *(size_t *)((char *)old - 16); memcpy(b + 16, old, o < size ? o : size); free((char *)old - 16); }
	return b + 16;
}
#undef Mem_Alloc
#undef Mem_Realloc
#undef Mem_Free
#undef Mem_AllocPool
#undef Mem_FreePool
#define Mem_Alloc(pool, size) clvm_realloc(NULL, size)
#define Mem_Realloc(pool, p, size) clvm_realloc(p, size)
#define Mem_Free(p) free((char *)(p) - 16)
#define Mem_AllocPool(name, flags, parent) ((mempool_t *)1)
#define Mem_FreePool(p) free((char *)vmpartspawner.themes - 16)

static client_state_t clvm_cl[2]; static client_static_t clvm_cls[2]; static sizebuf_t clvm_message[2];
static r_refdef_t clvm_refdef[2]; static host_static_t clvm_host; static viddef_t clvm_vid;
static prvm_prog_t clvm_progs[2][PRVM_PROG_MAX];
#define SIDE clvm_side
#define cl clvm_cl[SIDE]
#define cls clvm_cls[SIDE]
#define cl_message clvm_message[SIDE]
#define r_refdef clvm_refdef[SIDE]
#define prvm_prog_list clvm_progs[SIDE]
#define vmpartspawner clvm_spawner[SIDE]
#define host clvm_host
#define vid clvm_vid
#define palette_rgb_pantscolormap clvm_pantscolormap
#define palette_rgb_shirtcolormap clvm_shirtcolormap
static unsigned char palette_rgb_pantscolormap[16][3], palette_rgb_shirtcolormap[16][3];

static unsigned clvm_hash(unsigned a, unsigned b) { a = (a ^ b) * 16777619u; a ^= a >> 13; a *= 2654435761u; return a ^ a >> 16; }

// strings are numbers in this table, temporary ones are counted
static const char *clvm_strings[] = {"", "tag0", "BONE1", "bone4", "tag2", "nosuch", "run", "Idle3", "gfx/a", "$whiteimage", "bone12", NULL};
enum { CLVM_STRINGS = 12 };
static char clvm_long[400];
#undef PRVM_GetString
#undef PRVM_SetTempString
#define PRVM_GetString clvm_getstring
#define PRVM_SetTempString clvm_settempstring
static const char *clvm_getstring(prvm_prog_t *prog, int n) { const char *s = clvm_strings[(unsigned)n % CLVM_STRINGS]; return s ? s : clvm_long; }
static int clvm_settempstring(prvm_prog_t *prog, const char *s, size_t len) { clvm_print("tempstring \"%s\" %i\n", s, (int)len); return 1000 + (int)len; }
static unsigned clvm_edict_error(prvm_prog_t *prog, unsigned n, const char *file, int line) { clvm_error("bad edict %u\n", n); return 0; }
#define PRVM_EDICT_NUM_ERROR clvm_edict_error
static size_t clvm_strlcpy(char *dst, const char *src, size_t size, const char *func, unsigned line)
{
	size_t n = strnlen(src, size);
	if (n == size) { n = size - 1; clvm_print("%s: truncated\n", strncmp(func, "C_", 2) ? func : func + 2); }
	memcpy(dst, src, n); dst[n] = 0; return n;
}
#define dp__strlcpy clvm_strlcpy
#define PRVM_ED_Alloc clvm_ed_alloc
static prvm_edict_t *clvm_ed_alloc(prvm_prog_t *prog);

static double clvm_clock[2];
static double clvm_dirtytime(void) { static const double step[8] = {0.25, 0.5, 1, -3, 0.125, 2000, 0.75, 2}; int n = (int)clvm_clock[clvm_side]++; return 100000 + n * 0.001 + step[n & 7]; }
#define Sys_DirtyTime clvm_dirtytime
static void clvm_relink(int mask) { clvm_print("relink %i\n", mask); }
#define CSQC_RelinkAllEntities clvm_relink
static void clvm_recalcdraw(void) { clvm_print("recalc draw\n"); }
#define DrawQ_RecalcView clvm_recalcdraw
static void clvm_recalcview(void);
#define CSQC_R_RecalcView clvm_recalcview

// a message of shorts
static short clvm_shorts[64]; static int clvm_numshorts;
#undef MSG_ReadShort
#define MSG_ReadShort clvm_readshort
static int clvm_readshort(sizebuf_t *sb) { if (sb->readcount >= clvm_numshorts) { sb->badread = true; return -1; } return clvm_shorts[sb->readcount++]; }

// an edict is in the box if its number says so
static unsigned clvm_boxseed;
static int clvm_entitiesinbox(world_t *world, const float *mins, const float *maxs, int max, prvm_edict_t **list)
{
	prvm_prog_t *prog = CLVM_prog; int i, n = 0;
	clvm_floats("box", mins, 3); clvm_floats("to", maxs, 3);
	for (i = 1;i < prog->num_edicts;i++) if (!prog->edicts[i].free && clvm_hash(clvm_boxseed, i) % 3) list[n++] = prog->edicts + i;
	return n;
}
#define World_EntitiesInBox clvm_entitiesinbox

static model_t clvm_meshes[2][2]; static texture_t clvm_texture;
#undef CL_Mesh_UI
#undef CL_Mesh_Scene
#define CL_Mesh_UI() (&clvm_meshes[SIDE][0])
#define CL_Mesh_Scene() (&clvm_meshes[SIDE][1])
static texture_t *clvm_gettexture(model_t *mod, const char *name, int drawflags, int texflags, int materialflags)
{
	clvm_print("texture %i \"%s\" %i %i %x\n", (int)(mod - clvm_meshes[clvm_side]), name, drawflags, texflags, materialflags); return &clvm_texture;
}
#define Mod_Mesh_GetTexture clvm_gettexture
#define R_Mod_DrawSky NULL
#define R_Mod_DrawAddWaterPlanes NULL

static particle_t clvm_particle[2]; static int clvm_noparticle;
static particle_t *clvm_newparticle(const vec3_t o, unsigned short type, int c1, int c2, int tex, float size, float sizeinc, float alpha, float fade, float gravity, float bounce, float px, float py, float pz, float vx, float vy, float vz,
	float air, float liquid, float oj, float vj, qbool quality, float life, float stretch, pblend_t blend, porientation_t orient, int s1, int s2, int stex, float salpha, float ssize, float angle, float spin, float tint[4])
{
	const float f[] = {o[0], o[1], o[2], size, sizeinc, alpha, fade, gravity, bounce, px, py, pz, vx, vy, vz, air, liquid, oj, vj, life, stretch, salpha, ssize, angle, spin};
	clvm_print("particle %i %i %i %i %i %i %i %i %i %i %i", type, c1, c2, tex, quality, blend, orient, s1, s2, stex, tint != NULL); clvm_floats("", f, 25);
	return clvm_noparticle ? NULL : clvm_particle + clvm_side;
}
#define CL_NewParticle clvm_newparticle
"##;

/// (the C, what the reference has instead): each of these uses memory that isn't there, or that it hasn't set
const FIXES: &[(&str, &str)] = &[
    // where the light is taken if CL_GetTagMatrix fails
    ("\tprvm_vec3_t modellight_origin;\n", "\tprvm_vec3_t modellight_origin = {0, 0, 0};\n"),
    // skel_build without a model
    ("\tfirstbone = max(0, firstbone);\n\tlastbone = min(lastbone, model->num_bones - 1);\n", "\tif (!model) return;\n\tfirstbone = max(0, firstbone);\n\tlastbone = min(lastbone, model->num_bones - 1);\n"),
    // find functions with a field that is past the end
    ("\tif(chainfield < 0)\n\t\tprog->error_cmd(\"VM_CL_findradius", "\tif(chainfield < 0 || chainfield >= prog->entityfields)\n\t\tprog->error_cmd(\"VM_CL_findradius"),
    ("\tif(chainfield < 0)\n\t\tprog->error_cmd(\"VM_CL_findbox", "\tif(chainfield < 0 || chainfield >= prog->entityfields)\n\t\tprog->error_cmd(\"VM_CL_findbox"),
];

/// the parts of a file in #ifdef or #ifndef XRS_RUST (not those within a function), with both versions
fn ported(src: &str) -> String {
    let (mut out, mut depth, mut inside) = (String::new(), 0, false);
    for line in src.split_inclusive('\n') {
        if line.starts_with("#if") {
            inside |= depth == 0 && (line.starts_with("#ifdef XRS_RUST") || line.starts_with("#ifndef XRS_RUST"));
            depth += 1;
        }
        if inside && !line.starts_with("#include") {
            out += line;
        }
        if line.starts_with("#endif") {
            depth -= 1;
            inside &= depth > 0;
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
    println!("cargo:rerun-if-changed=difftest/clvm_driver.c");
    read("xrs_clvm.h");
    read("csprogs.h");
    let (matrixlib, clmain, prvm, alias, shared_c, collision) =
        (read("matrixlib.c"), read("cl_main.c"), read("prvm_cmds.c"), read("model_alias.c"), read("model_shared.c"), read("cl_collision.c"));
    let (cmds, progs) = (read("clvm_cmds.c"), read("csprogs.c"));

    // what both sides use: the real C, as functions of other names
    let mut shared = span(&matrixlib, "const matrix4x4_t identitymatrix =", "};\n");
    for f in [
        "Copy (", "CreateIdentity (", "Clear (", "Concat (", "Transform (", "CreateFromQuakeEntity(", "Invert_Simple (", "FromVectors(", "ToVectors(", "OriginFromMatrix (", "FromBonePose7s(", "Accumulate (", "Normalize3 (", "Interpolate (",
        "FromArray12FloatGL(", "FromOriginQuat(",
    ] {
        shared += &function(&matrixlib, &format!("void Matrix4x4_{f}"));
    }
    shared += &function(&matrixlib, "int Matrix4x4_Invert_Full (");
    shared += &function(&matrixlib, "double Matrix4x4_ScaleFromMatrix (");
    shared += &function(&collision, "model_t *CL_GetModelByIndex(");
    shared += &function(&collision, "model_t *CL_GetModelFromEdict(");
    for f in ["Mod_Alias_GetTagMatrix(", "Mod_Alias_GetExtendedTagInfoForIndex(", "Mod_Alias_GetTagIndexForName("] {
        shared += &function(&alias, &format!("int {f}"));
    }
    for f in ["VM_GenerateFrameGroupBlend(", "VM_FrameBlendFromFrameGroupBlend(", "VM_RemoveEdictSkeleton(", "VM_UpdateEdictSkeleton("] {
        shared += &function(&prvm, &format!("void {f}"));
    }
    shared += &function(&clmain, "void CL_UpdateRenderEntity(");
    shared += &function(&clmain, "void CL_SetEntityColormapColors(");
    shared += &function(&clmain, "entity_render_t *CL_NewTempEntity(");
    shared += &function(&shared_c, "msurface_t *Mod_Mesh_AddSurface(");
    shared += &function(&shared_c, "int Mod_Mesh_IndexForVertex(");
    shared += &function(&shared_c, "void Mod_Mesh_AddTriangle(");
    shared += &function(&shared_c, "void Mod_BuildNormals(");

    let mut c = String::from(STUBS);
    let functions = defined(&shared);
    for n in functions.keys() {
        c += &format!("#undef {n}\n#define {n} clvm_{n}\n");
    }
    c += "#define identitymatrix clvm_identitymatrix\n";
    // the engine's names, but variables of this file
    for v in [
        "vid_conwidth", "vid_conheight", "v_flipped", "r_drawworld", "r_fullbright", "r_lerpsprites", "r_lerpmodels", "developer_extra", "csqc_lowres", "csqc_polygons_defaultmaterial_nocullface", "cl_noplayershadow",
        "sv_gameplayfix_blowupfallenzombies", "sv_gameplayfix_findradiusdistancetobox", "mod_alias_supporttagscale", "prvm_statehash",
    ] {
        c += &format!("#define {v} clvm_{v}\nstatic cvar_t {v};\n");
    }
    for head in functions.values() {
        c += &format!("{head};\n");
    }
    c += &shared;
    c += &span(&cmds, "// particle theme struct\n", "}vmparticlespawner_t;\n");
    c += "static vmparticlespawner_t clvm_spawner[2];\n";

    // the port, both versions
    let mut body = function(&cmds, "static void VM_InitParticleSpawner (") + &ported(&cmds) + &ported(&progs);
    for (from, to) in FIXES {
        assert_eq!(body.matches(from).count(), 1, "{from}");
        body = body.replace(from, to);
    }
    let functions = defined(&body);
    let builtins: Vec<_> = functions.keys().filter(|n| n.starts_with("VM_CL_") && !n.ends_with("Globals")).collect();
    for (side, def) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        c += &format!("#undef XRS_RUST\n{def}#undef SIDE\n#define SIDE {}\n", (side == "R") as i32);
        for (n, head) in &functions {
            c += &format!("#define {n} {side}_{n}\n{head};\n");
        }
        if side == "R" {
            // (its names for the builtins replace these)
            c += "#include \"xrs_clvm.h\"\n";
        }
        c += &body;
        c += &format!("static const prvm_builtin_t clvm_{side}_table[] = {{{}}};\n", builtins.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", "));
        for n in functions.keys() {
            c += &format!("#undef {n}\n");
        }
    }
    c += "#undef SIDE\n#define SIDE clvm_side\nstatic const char *const clvm_names[] = {";
    for n in &builtins {
        c += &format!("\"{}\", ", &n[6..]);
    }
    c += "};\n";
    c += include_str!("clvm_driver.c");
    compile_engine_c(engine, out, "xrs_c_clvm", &c);
}
