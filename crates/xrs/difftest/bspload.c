// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// The surroundings of model_brush.c for tests/bspload_diff.rs. bspload.rs puts this around the whole file and compiles
// it twice: X is C_ with the original loaders and lookups, and R_ with the engine's calls into Rust (XRS_RUST).
// Everything of the engine that has a global name gets another one with X.

#include "quakedef.h"
#include "image.h"
#include "r_shadow.h"
#include "polygon.h"
#include "curves.h"
#include "wad.h"
#include "cl_collision.h"
#include <setjmp.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#undef vsnprintf
#undef snprintf

// ---- what the test sees (Settings, Output and Query in bspload_diff.rs) ----
typedef struct bspl_settings_s
{
	int dedicated, areaweighting, maxlightmapsize, maxtexturesize, stainmaps, nosurftextures, orientation;
	int lit; // 0: no .lit file, 1: one, 2: also .dlit, 3: a wrong one
	int skins;
	int external; // how many of 8 textures have external files
	int traceoutofsolid, reporttexture;
	float zerohull, impactnudge;
	int dump; // or only measure the time
}
bspl_settings_t;
typedef struct bspl_buffer_s { char *data; size_t len, size; } bspl_buffer_t;
typedef struct bspl_output_s
{
	bspl_buffer_t log, dump;
	double seconds;
}
bspl_output_t;
typedef struct bspl_query_s
{
	int model;
	float start[3], end[3], mins[3], maxs[3];
	int hit, skip, skipmaterial;
	float radius;
}
bspl_query_t;

static bspl_settings_t bspl_set;
static bspl_output_t *bspl_out;
static void bspl_put(bspl_buffer_t *b, const void *data, size_t n)
{
	if (b->len + n > b->size)
	{
		b->size = (b->len + n) * 2;
		b->data = (char *)realloc(b->data, b->size);
	}
	if (n)
		memcpy(b->data + b->len, data, n);
	b->len += n;
}
static void bspl_fail(const char *what)
{
	fprintf(stderr, "bspload test: %s\n", what);
	abort();
}

// ---- console ----
static void bspl_print(const char *f, ...)
{
	char b[8192];
	va_list a;
	va_start(a, f);
	vsnprintf(b, sizeof(b), f, a);
	va_end(a);
	bspl_put(&bspl_out->log, b, strlen(b));
}
static jmp_buf bspl_error;
static void bspl_host_error(const char *f, ...)
{
	char b[8192];
	va_list a;
	va_start(a, f);
	vsnprintf(b, sizeof(b), f, a);
	va_end(a);
	bspl_print("Host_Error: %s\n", b);
	longjmp(bspl_error, 1);
}
#define Con_Printf bspl_print
#define Con_DPrintf bspl_print
#define Con_Print(s) bspl_print("%s", s)
#define Con_DPrint(s) bspl_print("%s", s)
#define Host_Error bspl_host_error
#undef va
static char *bspl_va(char *buf, size_t size, const char *f, ...)
{
	va_list a;
	va_start(a, f);
	vsnprintf(buf, size, f, a);
	va_end(a);
	return buf;
}
#define va bspl_va
#define dpsnprintf snprintf
static size_t bspl_strlcpy(char *d, const char *s, size_t size)
{
	size_t n = strlen(s), c = n < size ? n : size - 1;
	memcpy(d, s, c);
	d[c] = 0;
	return n;
}
static size_t bspl_strlcat(char *d, const char *s, size_t size)
{
	size_t n = strlen(d);
	return n + bspl_strlcpy(d + n, s, size - n);
}
#undef dp_strlcpy
#undef dp_strlcat
#define dp_strlcpy bspl_strlcpy
#define dp_strlcat bspl_strlcat

// ---- memory: every block knows its pool and size, and has guard bytes behind it ----
typedef struct bspl_block_s
{
	struct bspl_block_s *next, *prev;
	size_t size;
	mempool_t *pool;
}
bspl_block_t;
static bspl_block_t bspl_blocks = {&bspl_blocks, &bspl_blocks};
#define BSPL_GUARD 16
#define POOL_MODEL ((mempool_t *)1)
#define POOL_TEMP ((mempool_t *)2)
static bspl_block_t *bspl_block(const void *data)
{
	return (bspl_block_t *)((char *)data - sizeof(bspl_block_t));
}
static void bspl_free(void *data)
{
	int i;
	bspl_block_t *b;
	// (the engine only complains)
	if (!data)
		return;
	b = bspl_block(data);
	for (i = 0;i < BSPL_GUARD;i++)
		if (((unsigned char *)data)[b->size + i] != 0xA5)
			bspl_fail("written past a block");
	b->next->prev = b->prev;
	b->prev->next = b->next;
	free(b);
}
static void *bspl_alloc(mempool_t *pool, void *old, size_t size)
{
	bspl_block_t *b;
	if (size == 0)
	{
		bspl_free(old);
		return NULL;
	}
	if (size > ((size_t)1 << 31))
	{
		// (Sys_Error in the engine, when there isn't as much)
		bspl_print("no memory\n");
		longjmp(bspl_error, 1);
	}
	b = (bspl_block_t *)calloc(1, sizeof(bspl_block_t) + size + BSPL_GUARD);
	if (!b)
		bspl_fail("no memory");
	b->size = size;
	b->pool = pool;
	memset((char *)(b + 1) + size, 0xA5, BSPL_GUARD);
	b->next = bspl_blocks.next;
	b->prev = &bspl_blocks;
	b->next->prev = b;
	b->prev->next = b;
	if (old)
	{
		memcpy(b + 1, old, min(size, bspl_block(old)->size));
		bspl_free(old);
	}
	return b + 1;
}
#undef Mem_Alloc
#undef Mem_AllocType
#undef Mem_Realloc
#undef Mem_Free
#define Mem_Alloc(pool, size) bspl_alloc(pool, NULL, size)
#define Mem_AllocType(pool, type, size) (type *)bspl_alloc(pool, NULL, size)
#define Mem_Realloc(pool, data, size) bspl_alloc(pool, data, size)
#define Mem_Free(data) bspl_free(data)
#define Mem_Size(data) (bspl_block(data)->size)
static mempool_t *bspl_temppool = POOL_TEMP;
#define tempmempool bspl_temppool

// ---- the engine's state ----
static model_t bspl_world, bspl_submodels[1100];
static int bspl_numsubmodels;
static model_t *bspl_loadmodel;
#define loadmodel bspl_loadmodel
static client_static_t bspl_cls;
#define cls bspl_cls
static viddef_t bspl_vid;
#define vid bspl_vid
static r_refdef_t bspl_refdef;
#define r_refdef bspl_refdef
static float bspl_sin[320];
#define mod_md3_sin bspl_sin
#define mod_base bspl_mod_base
static unsigned char *mod_base;
#define gamemode GAME_XONOTIC
#define developer_extra bspl_developer_extra
#define developer_loading bspl_developer_loading
#define r_smoothnormals_areaweighting bspl_r_smoothnormals_areaweighting
#define gl_max_lightmapsize bspl_gl_max_lightmapsize
#define cl_stainmaps bspl_cl_stainmaps
#define collision_impactnudge bspl_collision_impactnudge
#define sv_gameplayfix_q1bsptracelinereportstexture bspl_sv_gameplayfix_q1bsptracelinereportstexture
#define r_fullbrights bspl_r_fullbrights
#define vid_sRGB bspl_vid_sRGB
#define vid_sRGB_fallback bspl_vid_sRGB_fallback
#define gl_texturecompression_q3bsplightmaps bspl_gl_texturecompression_q3bsplightmaps
#define gl_texturecompression_q3bspdeluxemaps bspl_gl_texturecompression_q3bspdeluxemaps
#define collision_bih_fullrecursion bspl_collision_bih_fullrecursion
#define collision_debug_tracelineasbox bspl_collision_debug_tracelineasbox
#define collision_triangle_bevelsides bspl_collision_triangle_bevelsides
#define collision_triangle_axialsides bspl_collision_triangle_axialsides
static cvar_t developer_extra, developer_loading, r_smoothnormals_areaweighting, gl_max_lightmapsize, cl_stainmaps, collision_impactnudge, sv_gameplayfix_q1bsptracelinereportstexture;
static cvar_t r_fullbrights, vid_sRGB, vid_sRGB_fallback, gl_texturecompression_q3bsplightmaps, gl_texturecompression_q3bspdeluxemaps;
static cvar_t collision_bih_fullrecursion, collision_debug_tracelineasbox, collision_triangle_bevelsides, collision_triangle_axialsides;
#define CVAR_SET(name, v) (name.value = (v), name.integer = (int)(v))
#define Cvar_RegisterVariable(c) ((void)(c))
#define Cvar_SetQuick(c, v) ((void)(c))
#define CL_KeepaliveMessage(b) bspl_print("keepalive\n")

static unsigned long long bspl_hash(const void *data, size_t n)
{
	const unsigned char *p = (const unsigned char *)data;
	unsigned long long h = 1469598103934665603ULL;
	while (n--)
		h = (h ^ *p++) * 1099511628211ULL;
	return h;
}
#define CRC_Block(data, n) ((int)(bspl_hash(data, n) & 0xffff))
#define Com_BlockChecksum X(bspl_Com_BlockChecksum)
static unsigned Com_BlockChecksum(void *buffer, int length)
{
	return length < 0 ? 0 : (unsigned)bspl_hash(buffer, length);
}

// ---- textures ----
#define palette_rgb bspl_palette_rgb
#define palette_bgra_complete bspl_palette_bgra_complete
static unsigned char palette_rgb[256][3];
static unsigned int palette_bgra_complete[256];
static rtexture_t *bspl_upload(const char *name, int w, int h, const void *data, int type, int flags)
{
	static size_t n;
	bspl_print("upload %s %ix%i type %i flags %i%s\n", name, w, h, type, flags, data ? " with data" : "");
	return (rtexture_t *)(size_t)(bspl_hash(name, strlen(name)) & 0xffffff);
}
#define R_LoadTexture2D(pool, name, w, h, data, type, flags, mip, pal) bspl_upload(name, w, h, data, type, flags)
#define R_LoadTexture3D(pool, name, w, h, d, data, type, flags, mip, pal) bspl_upload(name, w, h, data, type, flags)
#define R_TextureWidth(t) 1
#define R_TextureHeight(t) 1
#define R_AllocTexturePool() (bspl_print("texture pool\n"), (rtexturepool_t *)3)
#define r_texture_blanknormalmap ((rtexture_t *)(size_t)65535)
#undef image_width
#undef image_height
#define image_width bspl_image_width
#define image_height bspl_image_height
static int image_width, image_height;

static skinframe_t bspl_skinframes[4096];
static int bspl_numskinframes;
static skinframe_t *bspl_skinframe(const char *how, const char *name, int flags, int w, int h, const void *data, size_t size)
{
	skinframe_t *s = &bspl_skinframes[bspl_numskinframes++ % 4096];
	memset(s, 0, sizeof(*s));
	s->hasalpha = strstr(name, "alpha") != NULL;
	bspl_print("skinframe %s %s flags %i %ix%i %llx\n", how, name, flags, w, h, data ? bspl_hash(data, size) : 0);
	return s;
}
static qbool bspl_external(const char *name)
{
	return (int)(bspl_hash(name, strlen(name)) >> 9 & 7) < bspl_set.external;
}
#define R_SkinFrame_LoadMissing() bspl_skinframe("missing", "", 0, 0, 0, NULL, 0)
#define R_SkinFrame_LoadExternal(name, flags, a, b) bspl_loadexternal(name, flags)
static skinframe_t *bspl_loadexternal(const char *name, int flags)
{
	return bspl_external(name) ? bspl_skinframe("external", name, flags, 0, 0, NULL, 0) : NULL;
}
#define R_SkinFrame_LoadInternalBGRA(name, flags, data, w, h, cw, ch, crc, srgb) bspl_skinframe("bgra", name, flags, w, h, data, (size_t)(w) * (h) * 4)
#define R_SkinFrame_LoadInternalQuake(name, flags, shirt, glow, data, w, h) bspl_skinframe("quake", name, flags, w, h, data, (size_t)(w) * (h))
static unsigned char *bspl_loadimage(const char *name)
{
	unsigned char *pixels;
	int i;
	if (!bspl_external(name))
		return NULL;
	image_width = 32;
	image_height = strstr(name, "2") ? 32 : 16;
	pixels = (unsigned char *)Mem_Alloc(tempmempool, image_width * image_height * 4);
	for (i = 0;i < image_width * image_height * 4;i++)
		pixels[i] = i * 7 ^ i >> 5;
	return pixels;
}
#define loadimagepixelsbgra(name, a, b, c, d) bspl_loadimage(name)
#define W_LoadTextureWadFile(name, complain) bspl_print("wad %s\n", name)
static unsigned char *bspl_wad(const char *name)
{
	unsigned char *pixels;
	if (!bspl_external(name))
		return NULL;
	image_width = image_height = 16;
	pixels = (unsigned char *)Mem_Alloc(tempmempool, 16 * 16 * 4);
	memset(pixels, name[0], 16 * 16 * 4);
	return pixels;
}
#define W_GetTextureBGRA(name) bspl_wad(name)
static unsigned char *bspl_convert(sizebuf_t *sb)
{
	// what it starts from, all of which it reads
	bspl_print("wad3 %i %i %llx\n", sb->readcount >= 0, sb->cursize, bspl_hash(sb->data, sb->cursize));
	return NULL;
}
#define W_ConvertWAD3TextureBGRA(sb) bspl_convert(sb)
static void bspl_stripextension(const char *in, char *out, size_t size)
{
	char *dot, b[1024];
	bspl_strlcpy(b, in, sizeof(b));
	if ((dot = strrchr(b, '.')))
		*dot = 0;
	bspl_strlcpy(out, b, size);
}
#define FS_StripExtension bspl_stripextension
static int bspl_lightsize;
static unsigned char *bspl_loadfile(const char *name, fs_offset_t *filesize)
{
	unsigned char *data;
	size_t i, n, l = strlen(name);
	if (!strcmp(name + l - 4, ".wal"))
	{
		if (!bspl_external(name))
			return NULL;
		*filesize = 1;
		data = (unsigned char *)Mem_Alloc(tempmempool, 1);
		data[0] = bspl_hash(name, l);
		return data;
	}
	if (!bspl_set.lit || (!strcmp(name + l - 5, ".dlit") && bspl_set.lit != 2))
		return NULL;
	n = 8 + bspl_lightsize * 3 + (bspl_set.lit == 3);
	data = (unsigned char *)Mem_Alloc(tempmempool, n + 1);
	memcpy(data, "QLIT\1\0\0\0", 8);
	for (i = 8;i < n;i++)
		data[i] = i * 13 ^ i >> 7 ^ l;
	*filesize = n;
	return data;
}
#define FS_LoadFile(name, pool, quiet, size) bspl_loadfile(name, size)
static void bspl_metadata(const unsigned char *f, int *w, int *h, int *contents)
{
	*w = 16 << (*f & 3);
	*h = 16 << (*f >> 2 & 3);
	*contents = *f & 16 ? Q2CONTENTS_SOLID : *f & 32 ? Q2CONTENTS_WATER : *f & 64 ? Q2CONTENTS_LAVA | Q2CONTENTS_TRANSLUCENT : 0;
}
#define LoadWAL_GetMetadata(f, size, w, h, flags, value, contents, name) bspl_metadata(f, w, h, contents)

#define Mod_CreateShaderPass X(bspl_Mod_CreateShaderPass)
texture_shaderpass_t *Mod_CreateShaderPass(mempool_t *mempool, skinframe_t *skinframe);
// what the shader of a texture is like depends on its name
static qbool bspl_shader(mempool_t *mempool, const char *modelname, texture_t *texture, const char *name, qbool warnmissing, qbool fallback, int defaulttexflags, int defaultmaterialflags)
{
	// (it overwrites the texture even if there is no shader)
	memset(texture, 0, sizeof(*texture));
	bspl_strlcpy(texture->name, name, sizeof(texture->name));
	bspl_print("shader %s\n", name);
	if (!strstr(name, "shader") && !fallback)
		return false;
	texture->basematerialflags = defaultmaterialflags;
	texture->surfaceflags = 5;
	texture->supercontents = SUPERCONTENTS_SOLID;
	texture->currentframe = texture;
	texture->materialshaderpass = texture->shaderpasses[0] = Mod_CreateShaderPass(mempool, bspl_skinframe("shader", name, 0, 0, 0, NULL, 0));
	return true;
}
#define Mod_LoadTextureFromQ3Shader bspl_shader

// ---- models ----
#define Mod_LoadSkinFiles() (loadmodel->numskins = bspl_set.skins, (skinfile_t *)NULL)
#define Mod_FreeSkinFiles(s) ((void)(s))
#define Mod_BuildAliasSkinsFromSkinFiles(skin, file, mesh, shader) bspl_skins(skin, mesh, shader)
static void bspl_skins(texture_t *skin, const char *meshname, const char *shadername)
{
	int i;
	bspl_print("skin %s %s\n", meshname, shadername);
	for (i = 0;i < loadmodel->numskins;i++)
	{
		texture_t *t = skin + i * loadmodel->num_texturesperskin;
		bspl_strlcpy(t->name, meshname, sizeof(t->name));
		t->supercontents = 1;
		t->surfaceflags = i;
	}
}
static model_t *bspl_findname(const char *name, const char *parentname)
{
	model_t *m = &bspl_submodels[bspl_numsubmodels++ % 1100];
	memset(m, 0, sizeof(*m));
	bspl_strlcpy(m->name, name, sizeof(m->name));
	return m;
}
#define Mod_FindName bspl_findname
#define Mod_SetDrawSkyAndWater(m) ((void)(m))
#define Mod_MakeSortedSurfaces(m) ((void)(m))
#define Mod_BuildVBOs() bspl_print("vbos\n")
// (the tree itself has its own test)
static int bspl_bihbuild(bih_t *bih, int numleafs, bih_leaf_t *leafs, int maxnodes, bih_node_t *nodes)
{
	memset(bih, 0, sizeof(*bih));
	bih->numleafs = numleafs;
	bih->leafs = leafs;
	bih->numnodes = bih->maxnodes = 1;
	bih->nodes = nodes;
	return 0;
}
#define BIH_Build(bih, numleafs, leafs, maxnodes, nodes, sort, scratch) bspl_bihbuild(bih, numleafs, leafs, maxnodes, nodes)
static colbrushf_t *bspl_newbrush(mempool_t *mempool, int numplanes, const colplanef_t *planes, int supercontents, int q3surfaceflags, const texture_t *texture, int hasaabbplanes)
{
	colbrushf_t *b;
	int i;
	bspl_print("brush %i planes %i %i %i %s\n", numplanes, supercontents, q3surfaceflags, hasaabbplanes, texture->name);
	if (numplanes >= 256)
		return NULL;
	for (i = 0;i < numplanes;i++)
		bspl_print(" %llx %i %s\n", bspl_hash(planes[i].normal, 16), planes[i].q3surfaceflags, planes[i].texture->name);
	b = (colbrushf_t *)Mem_Alloc(mempool, sizeof(*b));
	b->supercontents = supercontents;
	return b;
}
#define Collision_NewBrushFromPlanes bspl_newbrush

// functions that are only pointed at
#define FN(n) ((void *)(size_t)(0x1000 + n))
#define R_Mod_Draw FN(16)
#define R_Mod_DrawDepth FN(17)
#define R_Mod_DrawDebug FN(18)
#define R_Mod_DrawPrepass FN(19)
#define R_Mod_GetLightInfo FN(20)
#define R_Mod_CompileShadowMap FN(21)
#define R_Mod_DrawShadowMap FN(22)
#define R_Mod_DrawLight FN(23)
// and those that nothing here uses
#define UNUSED(...) (abort(), 0)
#define Mem_ExpandableArray_NewArray(...) abort()
#define Mem_ExpandableArray_FreeArray(...) abort()
#define Mem_ExpandableArray_AllocRecord(...) UNUSED()
#define Mem_ExpandableArray_IndexRange(...) UNUSED()
#define Mem_ExpandableArray_RecordAtIndex(...) UNUSED()
#define Collision_BrushForBox(...) abort()
#define Collision_TraceBrushBrushFloat(...) abort()
#define Collision_TraceBrushTriangleFloat(...) abort()
#define Collision_TraceLineBrushFloat(...) abort()
#define Collision_TraceLineTriangleFloat(...) abort()
#define Collision_TracePointBrushFloat(...) abort()
#define Image_MakesRGBColorsFromLinear_Lightmap(...) abort()
#define Matrix4x4_ConcatTranslate(...) abort()
#define Matrix4x4_CreateScale3(...) abort()
#define Matrix4x4_FromArrayDoubleD3D(...) abort()
#define Matrix4x4_Transform(...) abort()
#define Mod_RemoveDegenerateTriangles(...) UNUSED()
#define Mod_SnapVertices(...) abort()
#define PolygonD_Divide(...) abort()
#define PolygonD_QuadForPlane(...) abort()
#define Q3PatchAdjustTesselation(...) UNUSED()
#define Q3PatchDimForTess(...) UNUSED()
#define Q3PatchTesselateFloat(...) abort()
#define Q3PatchTesselationOnX(...) UNUSED()
#define Q3PatchTesselationOnY(...) UNUSED()
#define Q3PatchTriangleElements(...) abort()
#define com_token X(bspl_com_token)
#define com_token_len X(bspl_com_token_len)
static char com_token[MAX_INPUTLINE];
static unsigned com_token_len;

@ENGINE@

// ---- the model as bytes that don't depend on addresses ----
static void bspl_dumptag(const char *name)
{
	bspl_put(&bspl_out->dump, "\n@", 2);
	bspl_put(&bspl_out->dump, name, strlen(name) + 1);
}
#define PUT(v) bspl_put(&bspl_out->dump, &(v), sizeof(v))
// a whole block with its pool and size
static void bspl_dumpblock(const char *name, const void *data)
{
	bspl_dumptag(name);
	if (!data)
		return;
	bspl_put(&bspl_out->dump, &bspl_block(data)->pool, 8);
	bspl_put(&bspl_out->dump, &bspl_block(data)->size, 8);
	bspl_put(&bspl_out->dump, data, bspl_block(data)->size);
}
#define BLOCK(e) bspl_dumpblock(#e, e)
static int bspl_count(const void *data, size_t size)
{
	return data ? (int)(bspl_block(data)->size / size) : 0;
}
#define COUNT(p) bspl_count(p, sizeof(*(p)))
// a pointer as the number of the element of an array, its end counts too
static void *bspl_index(const void *p, const void *base, size_t elementsize, size_t count, const char *what)
{
	size_t o = (const char *)p - (const char *)base;
	if (!p)
		return NULL;
	if (!base || o % elementsize || o / elementsize > count)
		bspl_fail(what);
	return (void *)(o / elementsize + 1);
}
#define INDEX(p, base, count) (void *)((p) = bspl_index(p, base, sizeof(*(base)), count, #p " points nowhere"))
static void *bspl_node(const model_t *m, const void *n)
{
	const char *nodes = (const char *)m->brush.data_nodes;
	if (n && m->brush.num_nodes && (const char *)n >= nodes && (const char *)n < nodes + m->brush.num_nodes * sizeof(mnode_t))
		return bspl_index(n, nodes, sizeof(mnode_t), m->brush.num_nodes, "node");
	return n ? (void *)((size_t)bspl_index(n, m->brush.data_leafs, sizeof(mleaf_t), m->brush.num_leafs - 1, "leaf") | 1u << 31) : NULL;
}
static void *bspl_skinindex(const void *s)
{
	return bspl_index(s, bspl_skinframes, sizeof(skinframe_t), 4096, "skinframe");
}
static void bspl_dumptexture(const model_t *m, const texture_t *t)
{
	int i, j;
	texture_t c;
	memcpy(&c, t, sizeof(c));
	c.currentskinframe = (skinframe_t *)bspl_skinindex(c.currentskinframe);
	INDEX(c.currentframe, m->data_textures, m->num_textures);
	INDEX(c.skynoshadowtexture, m->data_textures, m->num_textures);
	for (i = 0;i < 2;i++)
		for (j = 0;j < 10;j++)
			INDEX(c.anim_frames[i][j], m->data_textures, m->num_textures);
	c.materialshaderpass = (texture_shaderpass_t *)(size_t)(c.materialshaderpass ? 1 : 0);
	c.shaderpasses[0] = NULL;
	PUT(c);
	if (t->materialshaderpass)
	{
		texture_shaderpass_t p;
		memcpy(&p, t->materialshaderpass, sizeof(p));
		p.skinframes[0] = (skinframe_t *)bspl_skinindex(p.skinframes[0]);
		PUT(p);
	}
}
// one of the brushes and sides of Quake 2 may be none of the map
static void *bspl_texture(const model_t *m, const texture_t *t)
{
	if (t && (t < m->data_textures || t >= m->data_textures + m->num_textures))
	{
		bspl_dumptexture(m, t);
		return (void *)-2;
	}
	return bspl_index(t, m->data_textures, sizeof(*t), m->num_textures, "texture");
}
static void bspl_dumpbih(const char *name, bih_t b)
{
	int i;
	// (the number of the texture of a surface that has none is made of addresses)
	for (i = 0;b.leafs && i < b.numleafs;i++)
		if (b.leafs[i].textureindex < 0 || b.leafs[i].textureindex >= bspl_world.num_textures)
			b.leafs[i].textureindex = -1;
	bspl_dumpblock(name, b.leafs);
	b.leafs = NULL;
	b.nodes = NULL;
	PUT(b);
}
static int bspl_compare(const void *a, const void *b)
{
	size_t x = *(const size_t *)a, y = *(const size_t *)b;
	return x < y ? -1 : x > y;
}
static void bspl_dumpblocks(void)
{
	bspl_block_t *m;
	size_t n = 0, *sizes;
	for (m = bspl_blocks.next;m != &bspl_blocks;m = m->next)
		n++;
	sizes = (size_t *)malloc((n + 1) * sizeof(size_t));
	n = 0;
	for (m = bspl_blocks.next;m != &bspl_blocks;m = m->next)
		sizes[n++] = m->size * 4 + (size_t)m->pool;
	qsort(sizes, n, sizeof(size_t), bspl_compare);
	bspl_dumptag("blocks");
	bspl_put(&bspl_out->dump, sizes, n * sizeof(size_t));
	free(sizes);
}
// the block that has something in it, which may be several arrays
static const void *bspl_containing(const void *p)
{
	bspl_block_t *m;
	for (m = bspl_blocks.next;m != &bspl_blocks;m = m->next)
		if ((const char *)p >= (const char *)(m + 1) && (const char *)p <= (const char *)(m + 1) + m->size)
			return m + 1;
	return NULL;
}
static void bspl_dumpmodel(model_t *m, qbool obj)
{
	int i, j;
	const char *base;
	static model_t c;
	model_t *w = &bspl_world;
	bspl_dumptag(m->name);
	bspl_dumpbih("collision_bih", m->collision_bih);
	bspl_dumpbih("render_bih", m->render_bih);
	memcpy(&c, m, sizeof(c));
	bspl_dumptag("light styles");
	for (i = 0;i < m->brushq1.num_lightstyles;i++)
	{
		const model_brush_lightstyleinfo_t *s = m->brushq1.data_lightstyleinfo + i;
		PUT(s->style);
		PUT(s->value);
		PUT(s->numsurfaces);
		j = s->surfacelist - m->modelsurfaces_sorted;
		PUT(j);
		bspl_put(&bspl_out->dump, s->surfacelist, s->numsurfaces * sizeof(int));
	}
	for (i = 0;i < MAX_MAP_HULLS;i++)
	{
		hull_t *h = &c.brushq1.hulls[i];
		if (h->clipnodes)
			h->clipnodes = (mclipnode_t *)(size_t)(h->clipnodes == m->brushq1.clipnodes ? 1 : 2);
		if (h->planes && h->planes != m->brush.data_planes)
			bspl_fail("planes of a hull");
		h->planes = NULL;
		// (the C has random sizes for those that don't exist)
		if (i > (m->brush.ishlbsp ? 3 : 2))
		{
			VectorClear(h->clip_mins);
			VectorClear(h->clip_maxs);
			VectorClear(h->clip_size);
		}
	}
	// where in their block the arrays are, and which are there
	base = (const char *)bspl_containing(m->surfmesh.data_vertex3f ? (const void *)m->surfmesh.data_vertex3f : m->surfmesh.data_element3i);
#define OFFSET(p) c.surfmesh.p = (void *)(m->surfmesh.p ? (size_t)((char *)m->surfmesh.p - base) + 1 : 0)
	if (obj)
		c.surfmesh.data_element3i = NULL;
	else
		OFFSET(data_element3i);
	OFFSET(data_vertex3f);
	OFFSET(data_svector3f);
	OFFSET(data_tvector3f);
	OFFSET(data_normal3f);
	OFFSET(data_texcoordtexture2f);
	OFFSET(data_texcoordlightmap2f);
	OFFSET(data_lightmapoffsets);
	OFFSET(data_element3s);
	if (m == w)
	{
		bspl_dumptag("textures");
		for (i = 0;i < m->num_textures;i++)
			bspl_dumptexture(m, m->data_textures + i);
		bspl_dumptag("surfaces");
		for (i = 0;i < COUNT(m->data_surfaces);i++)
		{
			msurface_t s;
			memcpy(&s, m->data_surfaces + i, sizeof(s));
			INDEX(s.texture, m->data_textures, m->num_textures);
			INDEX(s.lightmapinfo, m->data_surfaces_lightmapinfo, m->num_surfaces);
			PUT(s);
		}
		bspl_dumptag("lightmapinfo");
		for (i = 0;i < COUNT(m->data_surfaces_lightmapinfo);i++)
		{
			msurface_lightmapinfo_t s;
			memcpy(&s, m->data_surfaces_lightmapinfo + i, sizeof(s));
			INDEX(s.texinfo, m->brushq1.texinfo, m->brushq1.numtexinfo);
			if (s.samples && (s.samples < m->brushq1.lightdata || !m->brushq1.lightdata || s.samples > m->brushq1.lightdata + bspl_block(m->brushq1.lightdata)->size))
			{
				// white light for water
				BLOCK(s.samples);
				s.samples = (unsigned char *)-2;
			}
			else
				s.samples = (unsigned char *)bspl_index(s.samples, m->brushq1.lightdata, 1, m->brushq1.lightdata ? bspl_block(m->brushq1.lightdata)->size : 0, "samples");
			s.nmapsamples = (unsigned char *)bspl_index(s.nmapsamples, m->brushq1.nmaplightdata, 1, m->brushq1.nmaplightdata ? bspl_block(m->brushq1.nmaplightdata)->size : 0, "nmapsamples");
			if (s.stainsamples)
			{
				const unsigned char *b = (const unsigned char *)bspl_containing(s.stainsamples);
				if (!b || *b != 255)
					bspl_fail("stainsamples");
				s.stainsamples = (unsigned char *)(s.stainsamples - b + 1);
			}
			PUT(s);
		}
		bspl_dumpblock("mesh", base);
		if (obj)
			BLOCK(m->surfmesh.data_element3i);
		else
			BLOCK(m->modelsurfaces_sorted);
		BLOCK(m->brush.data_planes);
		BLOCK(m->brush.data_leafbrushes);
		if (!obj)
		{
			BLOCK(m->brush.data_leafsurfaces);
			BLOCK(m->brush.data_pvsclusters);
		}
		BLOCK(m->brush.entities);
		BLOCK(m->brushq1.submodels);
		BLOCK(m->brushq1.vertexes);
		BLOCK(m->brushq1.edges);
		BLOCK(m->brushq1.texinfo);
		BLOCK(m->brushq1.surfedges);
		BLOCK(m->brushq1.clipnodes);
		BLOCK(m->brushq1.hulls[0].clipnodes);
		BLOCK(m->brushq1.lightdata);
		BLOCK(m->brushq1.nmaplightdata);
		BLOCK(m->brushq1.lightmapupdateflags);
		BLOCK(m->brushq3.data_lightmaps);
		BLOCK(m->brushq3.data_deluxemaps);
		bspl_dumptag("nodes");
		for (i = 0;i < m->brush.num_nodes;i++)
		{
			mnode_t n;
			memcpy(&n, m->brush.data_nodes + i, sizeof(n));
			INDEX(n.plane, m->brush.data_planes, m->brush.num_planes);
			n.parent = bspl_node(m, n.parent);
			n.children[0] = bspl_node(m, n.children[0]);
			n.children[1] = bspl_node(m, n.children[1]);
			PUT(n);
		}
		bspl_dumptag("leafs");
		for (i = 0;i < m->brush.num_leafs;i++)
		{
			mleaf_t n;
			memcpy(&n, m->brush.data_leafs + i, sizeof(n));
			n.parent = bspl_node(m, n.parent);
			INDEX(n.firstleafsurface, m->brush.data_leafsurfaces, m->brush.num_leafsurfaces);
			INDEX(n.firstleafbrush, m->brush.data_leafbrushes, m->brush.num_leafbrushes);
			PUT(n);
		}
		bspl_dumptag("brushsides");
		for (i = 0;i < m->brush.num_brushsides;i++)
		{
			q3mbrushside_t s;
			memcpy(&s, m->brush.data_brushsides + i, sizeof(s));
			INDEX(s.plane, m->brush.data_planes, m->brush.num_planes);
			s.texture = s.texture == &mod_q1bsp_texture_solid ? (texture_t *)-3 : (texture_t *)bspl_texture(m, s.texture);
			PUT(s);
		}
		bspl_dumptag("brushes");
		for (i = 0;i < m->brush.num_brushes;i++)
		{
			q3mbrush_t b;
			memcpy(&b, m->brush.data_brushes + i, sizeof(b));
			b.colbrushf = (colbrushf_t *)(size_t)(b.colbrushf ? 1 : 0);
			INDEX(b.firstbrushside, m->brush.data_brushsides, m->brush.num_brushsides);
			b.texture = (texture_t *)bspl_texture(m, b.texture);
			PUT(b);
		}
		if (m->brush.solidskyskinframe)
			bspl_dumptag("sky");
	}
	else
	{
		// same arrays as the whole map
#define SAME(p) if (m->p != w->p) bspl_fail("submodel differs in " #p);
		SAME(data_surfaces) SAME(data_textures) SAME(surfmesh.data_vertex3f) SAME(brush.data_nodes) SAME(brush.data_leafs)
	}
	// everything else in model_t as it is, without the pointers dumped above
#define NONE(p) c.p = NULL;
	memset(&c.collision_bih, 0, sizeof(c.collision_bih));
	memset(&c.render_bih, 0, sizeof(c.render_bih));
	NONE(modeldatatypestring) NONE(modelsurfaces_sorted) NONE(data_surfaces) NONE(data_textures) NONE(data_surfaces_lightmapinfo) NONE(skinscenes)
	NONE(brush.entities) NONE(brush.submodels) NONE(brush.data_planes) NONE(brush.data_nodes) NONE(brush.data_leafs) NONE(brush.data_leafbrushes)
	NONE(brush.data_leafsurfaces) NONE(brush.data_brushes) NONE(brush.data_brushsides) NONE(brush.data_pvsclusters) NONE(brush.parentmodel)
	NONE(brush.solidskyskinframe) NONE(brush.alphaskyskinframe)
	NONE(brush.SuperContentsFromNativeContents) NONE(brush.NativeContentsFromSuperContents) NONE(brush.TraceLineOfSight) NONE(brush.GetPVS) NONE(brush.FatPVS)
	NONE(brush.BoxTouchingPVS) NONE(brush.BoxTouchingLeafPVS) NONE(brush.BoxTouchingVisibleLeafs) NONE(brush.FindBoxClusters) NONE(brush.LightPoint)
	NONE(brush.FindNonSolidLocation) NONE(brush.AmbientSoundLevelsForPoint) NONE(brush.RoundUpToHullSize) NONE(brush.PointInLeaf)
	NONE(TraceBox) NONE(TraceBrush) NONE(TraceLine) NONE(TracePoint) NONE(TraceLineAgainstSurfaces) NONE(PointSuperContents)
	NONE(brushq1.submodels) NONE(brushq1.vertexes) NONE(brushq1.edges) NONE(brushq1.texinfo) NONE(brushq1.surfedges) NONE(brushq1.clipnodes)
	NONE(brushq1.lightdata) NONE(brushq1.nmaplightdata) NONE(brushq1.lightmapupdateflags) NONE(brushq1.data_lightstyleinfo)
	NONE(brushq3.data_lightmaps) NONE(brushq3.data_deluxemaps)
	if ((m->brush.parentmodel != NULL) != (m != w))
		bspl_fail("parentmodel");
	bspl_dumptag("model_t");
	PUT(c);
}

void X(bspload_buffers)(bspl_output_t *o)
{
	free(o->log.data);
	free(o->dump.data);
	memset(o, 0, sizeof(*o));
}

static unsigned char *bspl_file;
/// frees the map that is loaded
void X(bspload_free)(void)
{
	while (bspl_blocks.next != &bspl_blocks)
		bspl_free(bspl_blocks.next + 1);
	free(bspl_file);
	bspl_file = NULL;
	bspl_numsubmodels = 0;
}

static qbool bspl_ready;
/// loads a map (format: Quake, Half-Life, BSP2, 2PSB, id Tech 2 and 3, OBJ), which stays loaded; false if that ended in Host_Error
qbool X(bspload)(int format, const unsigned char *file, size_t size, const bspl_settings_t *set, bspl_output_t *out)
{
	volatile qbool ok = false;
	int i, temporary = 0;
	struct timespec a, b;
	static void (*const loaders[])(model_t *, void *, void *) = {Mod_Q1BSP_Load, Mod_HLBSP_Load, Mod_BSP2_Load, Mod_2PSB_Load, Mod_IBSP_Load, Mod_OBJ_Load};
	bspl_set = *set;
	bspl_out = out;
	if (!bspl_ready)
	{
		bspl_ready = true;
		Mod_BrushInit();
		for (i = 0;i < 256;i++)
		{
			palette_rgb[i][0] = i * 7;
			palette_rgb[i][1] = i * 31 >> 2;
			palette_rgb[i][2] = i ^ 0x55;
			palette_bgra_complete[i] = i * 0x01030507u ^ 0xff000000u;
		}
		for (i = 0;i < 320;i++)
			bspl_sin[i] = sin(i * M_PI * 2.0 / 256.0);
	}
	// exactly as large as the file, in case something looks at memory behind it (the engine puts one 0 there)
	bspl_file = (unsigned char *)malloc(size + 1);
	memcpy(bspl_file, file, size);
	bspl_file[size] = 0;
	bspl_lightsize = size >= 4 + 9 * 8 ? BuffLittleLong(bspl_file + 4 + LUMP_LIGHTING * 8 + 4) : 0;
	memset(&bspl_world, 0, sizeof(bspl_world));
	bspl_strlcpy(bspl_world.name, "maps/test.bsp", sizeof(bspl_world.name));
	bspl_world.mempool = POOL_MODEL;
	loadmodel = &bspl_world;
	bspl_numskinframes = 0;
	image_width = image_height = 0;
	cls.state = set->dedicated ? ca_dedicated : ca_disconnected;
	vid.maxtexturesize_2d = set->maxtexturesize;
	CVAR_SET(developer_loading, 1);
	CVAR_SET(r_smoothnormals_areaweighting, set->areaweighting);
	CVAR_SET(gl_max_lightmapsize, set->maxlightmapsize);
	CVAR_SET(cl_stainmaps, set->stainmaps);
	CVAR_SET(r_nosurftextures, set->nosurftextures);
	CVAR_SET(mod_obj_orientation, set->orientation);
	CVAR_SET(mod_q1bsp_traceoutofsolid, set->traceoutofsolid);
	CVAR_SET(sv_gameplayfix_q1bsptracelinereportstexture, set->reporttexture);
	CVAR_SET(mod_q1bsp_zero_hullsize_cutoff, set->zerohull);
	CVAR_SET(collision_impactnudge, set->impactnudge);
	CVAR_SET(mod_recalculatenodeboxes, 1);
	CVAR_SET(mod_q3shader_default_refractive_index, 1.33);
	clock_gettime(CLOCK_MONOTONIC, &a);
	if (!setjmp(bspl_error))
	{
		loaders[format](&bspl_world, bspl_file, bspl_file + size);
		ok = true;
	}
	clock_gettime(CLOCK_MONOTONIC, &b);
	out->seconds = (b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) * 1e-9;
	if (ok && set->dump)
	{
		bspl_block_t *m;
		for (m = bspl_blocks.next;m != &bspl_blocks;m = m->next)
			temporary += m->pool != POOL_MODEL;
		bspl_print("%i temporary blocks left\n", temporary);
		bspl_dumpblocks();
		bspl_dumpmodel(&bspl_world, format == 5);
		for (i = 0;i < bspl_numsubmodels && i < 1100;i++)
			bspl_dumpmodel(&bspl_submodels[i], format == 5);
	}
	return ok;
}

/// only planes, nodes, leafs and visibility, from the lumps of a Quake 3 map
qbool X(bspload_q3tree)(const unsigned char *const *lumps, const size_t *sizes, bspl_output_t *out)
{
	int i, j;
	model_t *m = &bspl_world;
	const q3dplane_t *planes = (const q3dplane_t *)lumps[0];
	const q3dnode_t *nodes = (const q3dnode_t *)lumps[1];
	const q3dleaf_t *leafs = (const q3dleaf_t *)lumps[2];
	const q3dpvs_t *pvs = (const q3dpvs_t *)lumps[3];
	bspl_out = out;
	memset(m, 0, sizeof(*m));
	loadmodel = m;
	m->type = mod_brushq3;
	m->brush.num_planes = sizes[0] / sizeof(*planes);
	m->brush.num_nodes = sizes[1] / sizeof(*nodes);
	m->brush.num_leafs = sizes[2] / sizeof(*leafs);
	m->brush.data_planes = (mplane_t *)Mem_Alloc(POOL_MODEL, m->brush.num_planes * sizeof(mplane_t));
	m->brush.data_nodes = (mnode_t *)Mem_Alloc(POOL_MODEL, m->brush.num_nodes * sizeof(mnode_t));
	m->brush.data_leafs = (mleaf_t *)Mem_Alloc(POOL_MODEL, m->brush.num_leafs * sizeof(mleaf_t));
	for (i = 0;i < m->brush.num_planes;i++)
	{
		VectorCopy(planes[i].normal, m->brush.data_planes[i].normal);
		m->brush.data_planes[i].dist = planes[i].dist;
		PlaneClassify(m->brush.data_planes + i);
	}
	for (i = 0;i < m->brush.num_nodes;i++)
	{
		if (nodes[i].planeindex < 0 || nodes[i].planeindex >= m->brush.num_planes)
			return false;
		m->brush.data_nodes[i].plane = m->brush.data_planes + nodes[i].planeindex;
		for (j = 0;j < 2;j++)
		{
			int n = nodes[i].childrenindex[j];
			if (n >= m->brush.num_nodes || -1 - n >= m->brush.num_leafs)
				return false;
			m->brush.data_nodes[i].children[j] = n >= 0 ? m->brush.data_nodes + n : (mnode_t *)(m->brush.data_leafs - 1 - n);
		}
	}
	for (i = 0;i < m->brush.num_leafs;i++)
		m->brush.data_leafs[i].clusterindex = leafs[i].clusterindex;
	if (sizes[3] >= sizeof(*pvs) && sizes[3] >= sizeof(*pvs) + (size_t)pvs->numclusters * pvs->chainlength)
	{
		m->brush.num_pvsclusters = pvs->numclusters;
		m->brush.num_pvsclusterbytes = pvs->chainlength;
		m->brush.data_pvsclusters = (unsigned char *)Mem_Alloc(POOL_MODEL, pvs->numclusters * pvs->chainlength);
		memcpy(m->brush.data_pvsclusters, pvs + 1, pvs->numclusters * pvs->chainlength);
	}
	return true;
}

// ---- using the loaded map ----
static void bspl_puttrace(const model_t *m, trace_t *t)
{
	const texture_t *own[] = {&mod_q1bsp_texture_solid, &mod_q1bsp_texture_sky, &mod_q1bsp_texture_lava, &mod_q1bsp_texture_slime, &mod_q1bsp_texture_water};
	size_t i, n = 0;
	for (i = 0;i < 5;i++)
		if (t->hittexture == own[i])
			n = i + 1;
	if (t->hittexture)
		t->hittexture = (const texture_t *)(n ? n : 100 + (size_t)bspl_index(t->hittexture, m->data_textures, sizeof(texture_t), m->num_textures, "hittexture"));
	PUT(*t);
}

/// everything that can be looked up; the results go to the dump. With `times` only some, and without results.
void X(bspload_query)(const bspl_query_t *q, int count, int what, bspl_output_t *out)
{
	int i, j, n, list[8];
	float v[3];
	unsigned char ambient[6] = {0}, *pvs, *fat = NULL;
	trace_t t;
	size_t numbits = bspl_world.brush.num_leafs + bspl_world.brush.num_pvsclusters + 64;
	unsigned char *bits = (unsigned char *)malloc(numbits);
	struct timespec a, b;
	bspl_out = out;
	for (i = 0;i < (int)numbits;i++)
		bits[i] = (i * 2654435761u >> 13) & (i * 40503u >> 3);
	clock_gettime(CLOCK_MONOTONIC, &a);
	for (i = 0;i < count;i++, q++)
	{
		model_t *m = q->model && q->model <= bspl_numsubmodels ? &bspl_submodels[q->model - 1] : &bspl_world;
		switch (what)
		{
		case 1: // traces
			if (m->type != mod_brushq1)
				break;
			memset(&t, 0xff, sizeof(t));
			m->TraceBox(m, NULL, NULL, &t, q->start, q->mins, q->maxs, q->end, q->hit, q->skip, q->skipmaterial);
			bspl_puttrace(m, &t);
			memset(&t, 0xff, sizeof(t));
			m->TraceLine(m, NULL, NULL, &t, q->start, q->end, q->hit, q->skip, q->skipmaterial);
			bspl_puttrace(m, &t);
			memset(&t, 0xff, sizeof(t));
			m->TraceLineAgainstSurfaces(m, NULL, NULL, &t, q->start, q->end, q->hit, q->skip, q->skipmaterial);
			bspl_puttrace(m, &t);
			memset(&t, 0xff, sizeof(t));
			m->TracePoint(m, NULL, NULL, &t, q->start, q->hit, q->skip, q->skipmaterial);
			bspl_puttrace(m, &t);
			n = m->PointSuperContents(m, 0, q->start);
			PUT(n);
			break;
		case 2: // the tree
			n = Mod_BSP_PointInLeaf(m, q->start) - m->brush.data_leafs;
			PUT(n);
			memset(list, 0x55, sizeof(list));
			n = Mod_BSP_FindBoxClusters(m, q->mins, q->maxs, 8, list);
			PUT(n);
			PUT(list);
			n = Mod_BSP_BoxTouchingPVS(m, bits, q->mins, q->maxs);
			PUT(n);
			n = Mod_BSP_BoxTouchingLeafPVS(m, bits, q->mins, q->maxs);
			PUT(n);
			n = Mod_BSP_BoxTouchingVisibleLeafs(m, bits, q->mins, q->maxs);
			PUT(n);
			if (m->brush.num_pvsclusters)
			{
				pvs = Mod_BSP_GetPVS(m, q->start);
				n = pvs ? pvs - m->brush.data_pvsclusters : -1;
				PUT(n);
				for (j = 0;j < 2;j++)
				{
					n = Mod_BSP_FatPVS(m, q->start, q->radius, &fat, POOL_TEMP, j);
					PUT(n);
					bspl_put(&out->dump, fat, n);
				}
			}
			break;
		case 3:
			Mod_BSP_FindNonSolidLocation(m, q->start, v, q->radius);
			PUT(v);
			break;
		case 4:
			n = Mod_Q3BSP_TraceLineOfSight(&bspl_world, q->start, q->end, q->mins, q->maxs);
			PUT(n);
			memset(ambient, 1, sizeof(ambient));
			Mod_Q1BSP_AmbientSoundLevelsForPoint(m, q->start, ambient, q->hit & 7 ? 4 : 6);
			PUT(ambient);
			if (m->type == mod_brushq1)
			{
				n = Mod_Q1BSP_TraceLineOfSight(m, q->start, q->end, q->mins, q->maxs);
				PUT(n);
			}
			break;
		// one at a time, to measure
		case 10:
			m->TraceBox(m, NULL, NULL, &t, q->start, q->mins, q->maxs, q->end, q->hit, q->skip, q->skipmaterial);
			break;
		case 11:
			Mod_Q1BSP_TraceLineAgainstSurfaces(m, NULL, NULL, &t, q->start, q->end, q->hit, q->skip, q->skipmaterial);
			break;
		case 12:
			m->PointSuperContents(m, 0, q->start);
			break;
		case 13:
			Mod_BSP_FindBoxClusters(m, q->mins, q->maxs, 8, list);
			break;
		case 14:
			Mod_BSP_FatPVS(m, q->start, q->radius, &fat, POOL_TEMP, false);
			break;
		case 15:
			Mod_BSP_FindNonSolidLocation(m, q->start, v, q->radius);
			break;
		case 17:
			ambient[0] ^= Mod_BSP_PointInLeaf(m, q->start)->ambient_sound_level[0];
			break;
		case 18:
			ambient[0] ^= Mod_BSP_BoxTouchingPVS(m, bits, q->mins, q->maxs);
			break;
		case 16:
			Mod_Q3BSP_TraceLineOfSight(&bspl_world, q->start, q->end, q->mins, q->maxs);
			break;
		}
	}
	clock_gettime(CLOCK_MONOTONIC, &b);
	out->seconds = (b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) * 1e-9;
	bspl_free(fat);
	// (used, so that nothing above is left out)
	bits[0] = ambient[0];
	free(bits);
}
