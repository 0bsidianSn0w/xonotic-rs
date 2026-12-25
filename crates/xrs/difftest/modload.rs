// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/modload_diff.rs: all of model_alias.c twice, as it is without XRS_RUST (C_mlt_) and with it (R_mlt_, which
// calls the port), and what both need from the engine (mlt_): an allocator that keeps track, a log of everything
// printed and every callback, and errors that return to the test
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// functions and variables of the engine that the environment replaces
const ENVIRONMENT: &[&str] = &[
    "Con_DPrintf", "Con_Print", "Con_Printf", "Cvar_RegisterVariable", "developer_extra", "dpsnprintf", "dpvsnprintf", "dp__strlcat",
    "dp__strlcpy", "FS_LoadFile", "FS_StripExtension", "Host_Error", "Image_StripImageExtension", "loadmodel", "_Mem_Alloc", "_Mem_Free",
    "Mod_CollisionBIH_PointSuperContents_Mesh", "Mod_CollisionBIH_TraceBox", "Mod_CollisionBIH_TraceBrush", "Mod_CollisionBIH_TraceLine",
    "Mod_CollisionBIH_TracePoint_Mesh", "Mod_FreeSkinFiles", "Mod_LoadCustomMaterial", "Mod_LoadSkinFiles", "Mod_LoadTextureFromQ3Shader",
    "Mod_MakeCollisionBIH", "Mod_MakeSortedSurfaces", "Mod_ValidateElements", "r_fullbrights", "r_mipskins", "R_Mod_CompileShadowMap",
    "R_Mod_Draw", "R_Mod_DrawDebug", "R_Mod_DrawDepth", "R_Mod_DrawLight", "R_Mod_DrawPrepass", "R_Mod_DrawShadowMap", "r_nolerp_list",
    "R_SkinFrame_LoadExternal", "R_SkinFrame_LoadInternalQuake", "R_SkinFrame_LoadMissing", "r_smoothnormals_areaweighting", "Sys_HaveSSE",
    "tempmempool", "zonemempool", "Collision_TraceBrushTriangleMeshFloat", "Collision_TraceLineTriangleMeshFloat", "Collision_CalcPlanesForTriangleBrushFloat",
    "Matrix4x4_Accumulate", "Matrix4x4_Clear", "Matrix4x4_Concat", "Matrix4x4_FromArray12FloatD3D", "Matrix4x4_FromArray12FloatGL",
    "Matrix4x4_FromBonePose7s", "Matrix4x4_FromDoom3Joint", "Matrix4x4_FromOriginQuat", "Matrix4x4_Invert_Simple", "Matrix4x4_Normalize3",
    "Matrix4x4_ToArray12FloatD3D", "Matrix4x4_ToBonePose7s", "Matrix4x4_ToOrigin3Quat4Float", "R_ConcatTransforms", "identitymatrix",
    "cls", "gl_texturecompression", "gl_texturecompression_sprites", "Image_Copy8bitBGRA", "Mod_CreateShaderPass", "palette_bgra_transparent",
    "R_Model_Sprite_Draw", "R_SkinFrame_LoadInternalBGRA", "xrs_vmstr_truncated", "BuffBigFloat", "BuffBigLong", "BuffBigShort", "BuffLittleFloat", "BuffLittleLong", "BuffLittleShort",
];

/// originals in the other reference libraries
const ELSEWHERE: &[&str] = &[
    "Collision_BrushForBox", "Collision_TraceLineTriangleFloat", "Collision_TraceBrushBrushFloat", "Mod_BuildNormals",
    "Mod_BuildTextureVectorsFromNormals", "Mod_Skeletal_AnimateVertices_Generic", "Mod_Skeletal_AnimateVertices_SSE",
];

const LOADERS: &[&str] = &[
    "Mod_IDP0_Load", "Mod_IDP2_Load", "Mod_IDP3_Load", "Mod_ZYMOTICMODEL_Load", "Mod_DARKPLACESMODEL_Load", "Mod_PSKMODEL_Load",
    "Mod_INTERQUAKEMODEL_Load", "Mod_IDSP_Load", "Mod_IDS2_Load",
];

/// what model_alias.c defines
const OWN: &[&str] = &[
    "Mod_AliasInit", "Mod_Alias_GetTagMatrix", "Mod_Alias_GetExtendedTagInfoForIndex", "Mod_Alias_GetTagIndexForName",
    "Mod_BuildAliasSkinsFromSkinFiles", "Mod_Skeletal_FreeBuffers", "Mod_Skeletal_AnimateVertices_AllocBuffers", "Mod_Skeletal_BuildTransforms",
    "mod_alias_force_animated", "mod_alias_supporttagscale", "mod_md3_sin", "r_skeletal_use_sse", "r_skeletal_debugbone",
    "r_skeletal_debugbonecomponent", "r_skeletal_debugbonevalue", "r_skeletal_debugtranslatex", "r_skeletal_debugtranslatey",
    "r_skeletal_debugtranslatez",
    // model_sprite.c
    "Mod_SpriteInit", "r_mipsprites", "r_labelsprites_scale", "r_labelsprites_roundtopixels", "r_overheadsprites_perspective",
    "r_overheadsprites_pushback", "r_overheadsprites_scalex", "r_overheadsprites_scaley", "r_track_sprites", "r_track_sprites_flags",
    "r_track_sprites_scalew", "r_track_sprites_scaleh",
];

pub fn build(engine: &Path, out: &Path) {
    let read = |name: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(name).display());
        std::fs::read_to_string(engine.join(name)).unwrap()
    };
    for h in ["model_alias.h", "model_iqm.h", "model_dpmodel.h", "model_zymotic.h", "model_psk.h", "modelgen.h", "spritegn.h", "xrs_skins.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    // renamed before the headers declare them
    let mut names = String::new();
    for n in ENVIRONMENT {
        names += &format!("#define {n} mlt_{n}\n");
    }
    for n in ELSEWHERE {
        names += &format!("#define {n} C_{n}\n");
    }
    let (alias, sprite) = (read("model_alias.c"), read("model_sprite.c"));
    for prefix in ["C_mlt_", "R_mlt_"] {
        let mut c = names.clone();
        for n in LOADERS.iter().chain(OWN) {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        if prefix == "R_mlt_" {
            // (the engine's own two functions, which do the same)
            c += "#undef Mod_Skeletal_AnimateVertices_Generic\n#undef Mod_Skeletal_AnimateVertices_SSE\n\
                  #define Mod_Skeletal_AnimateVertices_Generic xrs_anim_skeletal_vertices\n#define Mod_Skeletal_AnimateVertices_SSE xrs_anim_skeletal_vertices\n";
            c += "#define XRS_RUST\n";
        }
        let sprite = format!("{c}{sprite}\nvoid {prefix}mipsprites(int on) {{ r_mipsprites.integer = on; }}\n");
        compile_engine_c(engine, out, &format!("xrs_modload_sprite_{}", if prefix == "C_mlt_" { "c" } else { "r" }), &sprite);
        c += &alias;
        // the static functions a model can point to, by number
        c += &format!("\nint {prefix}function(const void *p)\n{{\n\tconst void *f[] = {{(void *)Mod_MDLMD2MD3_TraceBox, (void *)Mod_MDLMD2MD3_TraceLine, (void *)Mod_MDL_AnimateVertices, (void *)Mod_MD3_AnimateVertices, (void *)Mod_Skeletal_AnimateVertices}};\n\tint i;\n\tfor (i = 0;i < 5;i++)\n\t\tif (p == f[i])\n\t\t\treturn i + 1;\n\treturn 0;\n}}\n");
        c += &format!("void {prefix}cvars(int force_animated, int supporttagscale) {{ mod_alias_force_animated.string = force_animated < 0 ? \"\" : \"x\"; mod_alias_force_animated.integer = force_animated; mod_alias_supporttagscale.integer = supporttagscale;\n#ifdef SSE_POSSIBLE\n\tr_skeletal_use_sse.integer = 1;\n#endif\n}}\n");
        compile_engine_c(engine, out, &format!("xrs_modload_{}", if prefix == "C_mlt_" { "c" } else { "r" }), &c);
    }

    let mut c = names;
    c += ENV_START;
    let matrixlib = read("matrixlib.c");
    for f in [
        "void Matrix4x4_Clear (", "void Matrix4x4_Concat (", "void Matrix4x4_Invert_Simple (", "void Matrix4x4_Accumulate (", "void Matrix4x4_Normalize3 (",
        "void Matrix4x4_FromArray12FloatGL(", "void Matrix4x4_FromArray12FloatD3D(", "void Matrix4x4_ToArray12FloatD3D(", "void Matrix4x4_FromOriginQuat(",
        "void Matrix4x4_FromDoom3Joint(", "void Matrix4x4_ToOrigin3Quat4Float(", "void Matrix4x4_FromBonePose7s(", "void Matrix4x4_ToBonePose7s(",
    ] {
        c += &function(&matrixlib, f);
    }
    c += &function(&read("mathlib.c"), "void R_ConcatTransforms (");
    let common = read("com_msg.c");
    for f in ["float BuffBigFloat (", "int BuffBigLong (", "short BuffBigShort (", "float BuffLittleFloat (", "int BuffLittleLong (", "short BuffLittleShort ("] {
        c += &function(&common, f);
    }
    let collision = read("collision.c");
    c += "#define COLLISION_SNAPSCALE (32.0f)\n#define COLLISION_SNAP (1.0f / COLLISION_SNAPSCALE)\n#define COLLISION_PLANE_DIST_EPSILON (2.0f / COLLISION_SNAPSCALE)\n#define COLLISION_EDGECROSS_MINLENGTH2 (1.0f / 4194304.0f)\n\
          extern cvar_t collision_triangle_bevelsides, collision_triangle_axialsides;\nstatic void Collision_ValidateBrush(colbrushf_t *b) { }\n";
    c += &function(&collision, "static void Collision_SnapCopyPoints(");
    c += &function(&collision, "static void Collision_CalcEdgeDirsForPolygonBrushFloat(");
    c += &function(&collision, "void Collision_CalcPlanesForTriangleBrushFloat(");
    c += &function(&collision, "void Collision_TraceBrushTriangleMeshFloat(");
    c += &function(&collision, "void Collision_TraceLineTriangleMeshFloat(");
    for prefix in ["C_mlt_", "R_mlt_"] {
        for l in LOADERS {
            c += &format!("void {prefix}{l}(model_t *, void *, void *);\n");
        }
    }
    c += "int mlt_run(int rust, int format, model_t *model, void *buffer, void *bufferend)\n{\n\tstatic void (*const loaders[2][9])(model_t *, void *, void *) = {\n";
    for prefix in ["C_mlt_", "R_mlt_"] {
        c += &format!("\t\t{{{}}},\n", LOADERS.iter().map(|l| format!("{prefix}{l}")).collect::<Vec<_>>().join(", "));
    }
    c += "\t};\n\tint error;\n\tloadmodel = model;\n\tmodel->mempool = (mempool_t *)&mlt_pools[0];\n\tmlt_side = rust;\n\tif (!rust)\n\t\tmlt_catch(true);\n\terror = sigsetjmp(mlt_jump, 1);\n\tif (!error)\n\t\tloaders[rust][format](model, buffer, bufferend);\n\tif (!rust)\n\t\tmlt_catch(false);\n\treturn error;\n}\n";
    compile_engine_c(engine, out, "xrs_modload_env", &c);
}

const ENV_START: &str = r##"
#include "quakedef.h"
#include "image.h"
#include "r_shadow.h"
#include <setjmp.h>
#include <signal.h>
#include <sys/mman.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#undef vsnprintf
#undef snprintf
#undef strcpy

// set by the test
struct { int skinfiles, extraskins, areaweighting; int animsize; const unsigned char *anim; } mlt_config;
void mlt_developer(int on);

static sigjmp_buf mlt_jump;
static char mlt_pools[3];
const matrix4x4_t identitymatrix = {{{1, 0, 0, 0}, {0, 1, 0, 0}, {0, 0, 1, 0}, {0, 0, 0, 1}}};
mempool_t *tempmempool = (mempool_t *)&mlt_pools[1], *zonemempool = (mempool_t *)&mlt_pools[2];
model_t *loadmodel;
cvar_t developer_extra, r_fullbrights = {.integer = 1}, r_mipskins = {.integer = 1}, r_nolerp_list = {.string = "models/nolerp.mdl"}, r_smoothnormals_areaweighting;
void mlt_areaweighting(int on) { r_smoothnormals_areaweighting.integer = on; }
void mlt_developer(int on) { developer_extra.integer = on; }

// --- the log
static char *mlt_logtext;
static size_t mlt_loglen, mlt_logsize;
static void mlt_vlog(const char *f, va_list args)
{
	char b[4096];
	size_t n;
	vsnprintf(b, sizeof(b), f, args);
	n = strlen(b);
	if (mlt_loglen + n + 1 > mlt_logsize)
		mlt_logtext = (char *)realloc(mlt_logtext, mlt_logsize = (mlt_loglen + n + 1) * 2);
	memcpy(mlt_logtext + mlt_loglen, b, n + 1);
	mlt_loglen += n;
}
static void mlt_log(const char *f, ...) { va_list a; va_start(a, f); mlt_vlog(f, a); va_end(a); }
const char *mlt_log_take(size_t *n) { *n = mlt_loglen; mlt_loglen = 0; return mlt_logtext; }
void Con_Printf(const char *f, ...) { va_list a; va_start(a, f); mlt_vlog(f, a); va_end(a); }
void Con_DPrintf(const char *f, ...) { va_list a; mlt_log("D:"); va_start(a, f); mlt_vlog(f, a); va_end(a); }
void Con_Print(const char *t) { mlt_log("%s", t); }
// the C crashes with some broken files: 3 as result
static void mlt_crash(int s) { siglongjmp(mlt_jump, 3); }
static void mlt_catch(int on)
{
	static struct sigaction old[2];
	struct sigaction new = {.sa_handler = mlt_crash, .sa_flags = SA_ONSTACK};
	sigaction(SIGSEGV, on ? &new : &old[0], on ? &old[0] : NULL);
	sigaction(SIGBUS, on ? &new : &old[1], on ? &old[1] : NULL);
}
void Host_Error(const char *f, ...) { va_list a; mlt_log("ERROR:"); va_start(a, f); mlt_vlog(f, a); va_end(a); siglongjmp(mlt_jump, 1); }
void Cvar_RegisterVariable(cvar_t *v) { }
#ifdef SSE_POSSIBLE
qbool Sys_HaveSSE(void) { return true; }
#endif

// --- strings
int dpvsnprintf(char *b, size_t size, const char *f, va_list args)
{
	int n = vsnprintf(b, size, f, args);
	if (n < 0 || (size_t)n >= size) { b[size - 1] = 0; return -1; }
	return n;
}
int dpsnprintf(char *b, size_t size, const char *f, ...) { int n; va_list a; va_start(a, f); n = dpvsnprintf(b, size, f, a); va_end(a); return n; }
size_t dp__strlcpy(char *dst, const char *src, size_t size, const char *func, unsigned line)
{
	char *p = (char *)memccpy(dst, src, 0, size);
	if (p)
		return p - 1 - dst;
	dst[size - 1] = 0;
	// (without the prefix of one unit)
	mlt_log("%s: truncated to %u: %s\n", func + (!strncmp(func + 1, "_mlt_", 5) ? 6 : 0), (unsigned)size - 1, dst);
	return size - 1;
}
size_t dp__strlcat(char *dst, const char *src, size_t size, const char *func, unsigned line) { size_t n = strlen(dst); return n + dp__strlcpy(dst + n, src, size - n, func, line); }
static void mlt_strip(const char *in, char *out, size_t size) { char *p; snprintf(out, size, "%s", in); p = strrchr(out, '.'); if (p) *p = 0; }
void Image_StripImageExtension(const char *in, char *out, size_t size) { mlt_strip(in, out, size); }
void FS_StripExtension(const char *in, char *out, size_t size) { mlt_strip(in, out, size); }

// --- memory: zeroed, with guards, in the order of allocation
typedef struct mlt_block_s { unsigned char *p; size_t size, alignment; const void *pool; } mlt_block_t;
static mlt_block_t mlt_blocks[4096];
static int mlt_numblocks;
int mlt_overruns;
#define GUARD 2048
// One arena for each side, apart from the heap: where the C writes far outside of its blocks it can't damage the test
// or the other model.
#define ARENA ((size_t)1 << 30)
#define PADDING ((size_t)1 << 26)
static unsigned char *mlt_arena[2];
static size_t mlt_used[2], mlt_live[2];
static int mlt_side;
static unsigned char *mlt_take(size_t size)
{
	unsigned char *p;
	size = (size + 63) & ~(size_t)63;
	if (!mlt_arena[mlt_side])
	{
		p = (unsigned char *)mmap(NULL, 2 * PADDING + ARENA, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE, -1, 0);
		if (p == MAP_FAILED) abort();
		mlt_arena[mlt_side] = p + PADDING;
	}
	if (!mlt_live[mlt_side])
		mlt_used[mlt_side] = 0;
	if (size > ARENA - mlt_used[mlt_side]) abort();
	p = mlt_arena[mlt_side] + mlt_used[mlt_side];
	mlt_used[mlt_side] += size;
	mlt_live[mlt_side]++;
	return p;
}
static void mlt_return(unsigned char *p) { mlt_live[mlt_arena[1] && p >= mlt_arena[1] && p < mlt_arena[1] + ARENA]--; }
static void mlt_checkblock(const mlt_block_t *b) { int i, bad = 0; for (i = 0;i < GUARD;i++) bad += (b->p[b->size + i] != 0xFD) + (b->p[-1 - i] != 0xFD); mlt_overruns += bad != 0; }
void _Mem_Free(void *p, const char *file, int line)
{
	int i;
	if (!p)
		return;
	for (i = mlt_numblocks - 1;i >= 0 && mlt_blocks[i].p != p;i--);
	if (i < 0) abort();
	mlt_checkblock(mlt_blocks + i);
	mlt_return((unsigned char *)p);
	memmove(mlt_blocks + i, mlt_blocks + i + 1, (--mlt_numblocks - i) * sizeof(*mlt_blocks));
}
void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t alignment, const char *file, int line)
{
	mlt_block_t b;
	if (size == 0)
	{
		if (old)
			_Mem_Free(old, file, line);
		return NULL;
	}
	if (size > (1u << 28) || mlt_numblocks == 4096) { mlt_log("ERROR: out of memory"); siglongjmp(mlt_jump, 2); }
	b.p = mlt_take(size + 2 * GUARD) + GUARD;
	b.size = size;
	b.alignment = alignment;
	b.pool = pool;
	memset(b.p - GUARD, 0xFD, GUARD);
	memset(b.p, 0, size);
	memset(b.p + size, 0xFD, GUARD);
	if (old)
	{
		int i;
		for (i = mlt_numblocks - 1;i >= 0 && mlt_blocks[i].p != old;i--);
		if (i < 0) abort();
		memcpy(b.p, old, min(size, mlt_blocks[i].size));
		_Mem_Free(old, file, line);
	}
	mlt_blocks[mlt_numblocks++] = b;
	return b.p;
}
int mlt_block(int i, mlt_block_t *out) { if (i >= mlt_numblocks) return 0; *out = mlt_blocks[i]; out->pool = (const void *)((const char *)out->pool - mlt_pools); mlt_checkblock(out); return 1; }
// forgets all blocks without freeing them: the test keeps two models at once, and frees them itself
void mlt_forget(void) { mlt_numblocks = 0; }
void mlt_release(unsigned char *p) { mlt_return(p); }

// --- skins and shaders
static unsigned mlt_hash(const char *s) { unsigned h = 2166136261u; while (*s) h = (h ^ (unsigned char)*s++) * 16777619u; return h ^ h >> 15; }
static skinframe_t mlt_frames[2] = {{.hasalpha = false}, {.hasalpha = true}};
qbool Mod_LoadTextureFromQ3Shader(struct mempool_s *pool, const char *modelname, texture_t *t, const char *name, qbool warn, qbool fallback, int texflags, int materialflags)
{
	unsigned h = mlt_hash(name);
	mlt_log("shader %s '%s' %i %i %x %x in %i\n", modelname, name, warn, fallback, texflags, materialflags, (int)(t - loadmodel->data_textures));
	if (!fallback && h & 1)
		return false;
	snprintf(t->name, sizeof(t->name), "%s", name);
	t->basematerialflags = materialflags | (h & 2 ? MATERIALFLAG_NODRAW : 0);
	return true;
}
void Mod_LoadCustomMaterial(struct mempool_s *pool, texture_t *t, const char *name, int supercontents, int materialflags, struct skinframe_s *frame)
{
	mlt_log("material '%s' %x %x in %i\n", name, supercontents, materialflags, (int)(t - loadmodel->data_textures));
	snprintf(t->name, sizeof(t->name), "%s", name);
	t->basematerialflags = materialflags;
}
skinframe_t *R_SkinFrame_LoadExternal(const char *name, int flags, qbool complain, qbool fallback)
{
	mlt_log("external '%s' %x\n", name, flags);
	return mlt_config.extraskins-- > 0 ? mlt_frames : NULL;
}
skinframe_t *R_SkinFrame_LoadInternalQuake(const char *name, int flags, int pants, int glow, const unsigned char *data, int width, int height)
{
	unsigned h = 0;
	int i;
	for (i = 0;i < width * height;i++)
		h = h * 31 + data[i];
	mlt_log("skin '%s' %x %i %i %ix%i %x\n", name, flags, pants, glow, width, height, h);
	return mlt_frames;
}
skinframe_t *R_SkinFrame_LoadMissing(void) { return mlt_frames; }
// sprites
client_static_t cls;
cvar_t gl_texturecompression, gl_texturecompression_sprites;
void mlt_sprites(int dedicated, int compress) { cls.state = dedicated ? ca_dedicated : ca_disconnected; gl_texturecompression.integer = compress & 1; gl_texturecompression_sprites.integer = compress >> 1; }
unsigned int palette_bgra_transparent[256] = {0xFF010203, 0xFF040506, 0x80070809};
void Image_Copy8bitBGRA(const unsigned char *in, unsigned char *out, int pixels, const unsigned int *pal) { while (pixels-- > 0) { memcpy(out, pal + *in++, 4); out += 4; } }
skinframe_t *R_SkinFrame_LoadInternalBGRA(const char *name, int flags, const unsigned char *data, int width, int height, int cw, int ch, int crc, qbool sRGB)
{
	unsigned h = 0;
	int i;
	for (i = 0;i < width * height * 4;i++)
		h = h * 31 + data[i];
	mlt_log("bgra '%s' %x %ix%i %i %i %i %i %x\n", name, flags, width, height, cw, ch, crc, sRGB, h);
	return mlt_frames + (h >> 7 & 1);
}
texture_shaderpass_t *Mod_CreateShaderPass(struct mempool_s *pool, struct skinframe_s *frame)
{
	texture_shaderpass_t *pass = (texture_shaderpass_t *)_Mem_Alloc(pool, NULL, sizeof(*pass), alignof(max_align_t), "", 0);
	pass->skinframes[0] = frame;
	return pass;
}
void R_Model_Sprite_Draw(entity_render_t *ent) { }
// (as dp__strlcpy above)
void xrs_vmstr_truncated(const char *func, size_t size, const char *dst) { mlt_log("%s: truncated to %u: %s\n", func, (unsigned)size - 1, dst); }
skinfile_t *Mod_LoadSkinFiles(void)
{
	static skinfile_t files[4];
	static skinfileitem_t items[4][2];
	int i;
	mlt_log("skinfiles\n");
	if (!mlt_config.skinfiles)
		return NULL;
	loadmodel->numskins = mlt_config.skinfiles;
	for (i = 0;i < mlt_config.skinfiles;i++)
	{
		files[i].next = i + 1 < mlt_config.skinfiles ? files + i + 1 : NULL;
		files[i].items = items[i];
		items[i][0].next = items[i] + 1;
		strcpy(items[i][0].name, "mesh0"); strcpy(items[i][0].replacement, "textures/a.tga");
		strcpy(items[i][1].name, i & 1 ? "default" : "mesh1"); strcpy(items[i][1].replacement, "textures/b.tga");
	}
	return files;
}
void Mod_FreeSkinFiles(skinfile_t *f) { mlt_log("freeskinfiles %i\n", f != NULL); }

// --- models
bih_t *Mod_MakeCollisionBIH(model_t *model, qbool render, bih_t *out) { mlt_log("bih %i %i\n", render, model == loadmodel && out == &model->collision_bih); return out; }
void Mod_MakeSortedSurfaces(model_t *model)
{
	int i;
	mlt_log("sort %i\n", model == loadmodel);
	for (i = 0;i < model->num_surfaces;i++)
		model->modelsurfaces_sorted[i] = model->modelsurfaces_sorted[i] * 3 + 1;
}
qbool C_Mod_ValidateElements(int *element3i, unsigned short *element3s, int numtriangles, int firstvertex, int numvertices, const char *filename, int fileline);
size_t C_mb_log_take(char *out);
qbool Mod_ValidateElements(int *element3i, unsigned short *element3s, int numtriangles, int firstvertex, int numvertices, const char *filename, int fileline)
{
	static char b[65536];
	qbool ok = C_Mod_ValidateElements(element3i, element3s, numtriangles, firstvertex, numvertices, filename, fileline);
	C_mb_log_take(b);
	mlt_log("validate %i %i %i %i: %i\n", element3s != NULL, numtriangles, firstvertex, numvertices, ok);
	return ok;
}
void R_Mod_Draw(struct entity_render_s *e) { }
void R_Mod_DrawDepth(struct entity_render_s *e) { }
void R_Mod_DrawDebug(struct entity_render_s *e) { }
void R_Mod_DrawPrepass(struct entity_render_s *e) { }
void R_Mod_CompileShadowMap(struct entity_render_s *e, vec3_t a, vec3_t b, float c, int d, const int *f) { }
void R_Mod_DrawShadowMap(int side, struct entity_render_s *e, const vec3_t a, const vec3_t b, float c, int d, const int *f, const unsigned char *g, const vec3_t h, const vec3_t i) { }
void R_Mod_DrawLight(struct entity_render_s *e, int a, const int *b, const unsigned char *c) { }
static void mlt_logv(const float *v) { mlt_log(" %a %a %a", v[0], v[1], v[2]); }
void Mod_CollisionBIH_TraceLine(model_t *m, const frameblend_t *f, const skeleton_t *s, trace_t *trace, const vec3_t start, const vec3_t end, int a, int b, int c)
{
	mlt_log("bihline %i %i %i %i %i", f != NULL, s != NULL, a, b, c); mlt_logv(start); mlt_logv(end); mlt_log("\n");
	memset(trace, 0, sizeof(*trace)); VectorCopy(end, trace->endpos);
}
void Mod_CollisionBIH_TraceBox(model_t *m, const frameblend_t *f, const skeleton_t *s, trace_t *trace, const vec3_t start, const vec3_t mins, const vec3_t maxs, const vec3_t end, int a, int b, int c)
{
	mlt_log("bihbox %i %i %i %i %i", f != NULL, s != NULL, a, b, c); mlt_logv(start); mlt_logv(mins); mlt_logv(maxs); mlt_logv(end); mlt_log("\n");
	memset(trace, 0, sizeof(*trace));
}
void Mod_CollisionBIH_TraceBrush(model_t *m, const frameblend_t *f, const skeleton_t *s, trace_t *trace, struct colbrushf_s *start, struct colbrushf_s *end, int a, int b, int c) { }
void Mod_CollisionBIH_TracePoint_Mesh(model_t *m, const frameblend_t *f, const skeleton_t *s, trace_t *trace, const vec3_t start, int a, int b, int c) { }
int Mod_CollisionBIH_PointSuperContents_Mesh(struct model_s *m, int frame, const vec3_t p) { return 0; }

unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet, fs_offset_t *size)
{
	unsigned char *p;
	mlt_log("load %s %i\n", path, quiet);
	if (!mlt_config.anim)
		return NULL;
	// (and some zeros after it, for the C to read past the end)
	p = (unsigned char *)Mem_Alloc(pool, mlt_config.animsize + 4096);
	memcpy(p, mlt_config.anim, mlt_config.animsize);
	*size = mlt_config.animsize;
	return p;
}
"##;
