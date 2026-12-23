// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// The surroundings of the Q3BSP loaders for tests/q3load_diff.rs. q3load.rs puts this around slices of the engine and
// compiles it twice: X is C_ with the original loaders, and R_ with the engine's calls into Rust (XRS_RUST).
// Everything is static except X(q3load) and X(q3load_free).

#include "quakedef.h"
#include "image.h"
#include "r_shadow.h"
#include "polygon.h"
#include "curves.h"
#include "wad.h"
#include "cl_collision.h"
#include "libcurl.h"
#include <setjmp.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#undef vsnprintf
#undef snprintf

// ---- what the test sees (Settings and Output in q3load_diff.rs) ----
typedef struct q3l_settings_s
{
	int dedicated, developer, srgblightmaps, srgb, srgbfallback, srgb3d, areaweighting, mergepower, maxtexturesize;
	int lightgridtexture, recalculatenodeboxes, portalize, nolightmaps, deluxemapping, compress;
	int maxvertices, collisionmaxvertices;
	float tolerance; int mintess, maxtess;
	float collisiontolerance; int collisionmintess, collisionmaxtess;
	float cellsize[3];
	// external lightmaps: how many, their size, and the size of the last one
	int externals, externalwidth, externalheight, lastwidth, lastheight;
	int dump; // or only measure the time
}
q3l_settings_t;
typedef struct q3l_buffer_s { char *data; size_t len, size; } q3l_buffer_t;
typedef struct q3l_output_s
{
	q3l_buffer_t log, dump;
	double seconds, slowest[24];
}
q3l_output_t;

static q3l_settings_t q3l_set;
static q3l_output_t *q3l_out;
static void q3l_put(q3l_buffer_t *b, const void *data, size_t n)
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

// ---- console ----
static void q3l_print(const char *f, ...)
{
	char b[8192];
	va_list a;
	va_start(a, f);
	vsnprintf(b, sizeof(b), f, a);
	va_end(a);
	q3l_put(&q3l_out->log, b, strlen(b));
}
static jmp_buf q3l_error;
static void q3l_host_error(const char *f, ...)
{
	char b[8192];
	va_list a;
	va_start(a, f);
	vsnprintf(b, sizeof(b), f, a);
	va_end(a);
	q3l_print("Host_Error: %s\n", b);
	longjmp(q3l_error, 1);
}
#define Con_Printf q3l_print
#define Con_DPrintf q3l_print
#define Con_Print(s) q3l_print("%s", s)
#define Con_DPrint(s) q3l_print("%s", s)
#define Host_Error q3l_host_error
#undef va
static char *q3l_va(char *buf, size_t size, const char *f, ...)
{
	va_list a;
	va_start(a, f);
	vsnprintf(buf, size, f, a);
	va_end(a);
	return buf;
}
#define va q3l_va
#define dpsnprintf snprintf
static size_t q3l_strlcpy(char *d, const char *s, size_t size)
{
	size_t n = strlen(s), c = n < size ? n : size - 1;
	memcpy(d, s, c);
	d[c] = 0;
	return n;
}
#define dp__strlcpy(a, b, c, f, l) q3l_strlcpy(a, b, c)
#undef dp_strlcpy
#define dp_strlcpy q3l_strlcpy

// ---- memory: every block knows its pool and size, and has guard bytes behind it ----
typedef struct q3l_block_s
{
	struct q3l_block_s *next, *prev;
	size_t size;
	mempool_t *pool;
}
q3l_block_t;
static q3l_block_t q3l_blocks = {&q3l_blocks, &q3l_blocks};
#define Q3L_GUARD 16
#define POOL_MODEL ((mempool_t *)1)
#define POOL_TEMP ((mempool_t *)2)
static q3l_block_t *q3l_block(const void *data)
{
	return (q3l_block_t *)((char *)data - sizeof(q3l_block_t));
}
static void q3l_check(q3l_block_t *b)
{
	int i;
	unsigned char *g = (unsigned char *)(b + 1) + b->size;
	for (i = 0;i < Q3L_GUARD;i++)
		if (g[i] != 0xA5)
		{
			fprintf(stderr, "q3load test: written past a block of %zu bytes\n", b->size);
			abort();
		}
}
static void q3l_free(void *data)
{
	q3l_block_t *b = q3l_block(data);
	q3l_check(b);
	b->next->prev = b->prev;
	b->prev->next = b->next;
	free(b);
}
static void *q3l_alloc(mempool_t *pool, void *old, size_t size)
{
	q3l_block_t *b;
	if (size == 0)
	{
		if (old)
			q3l_free(old);
		return NULL;
	}
	if (size > ((size_t)1 << 31))
	{
		fprintf(stderr, "q3load test: %zu bytes wanted\n", size);
		abort();
	}
	b = (q3l_block_t *)calloc(1, sizeof(q3l_block_t) + size + Q3L_GUARD);
	b->size = size;
	b->pool = pool;
	memset((char *)(b + 1) + size, 0xA5, Q3L_GUARD);
	b->next = q3l_blocks.next;
	b->prev = &q3l_blocks;
	b->next->prev = b;
	b->prev->next = b;
	if (old)
	{
		memcpy(b + 1, old, min(size, q3l_block(old)->size));
		q3l_free(old);
	}
	return b + 1;
}
#undef Mem_Alloc
#undef Mem_Realloc
#undef Mem_Free
#define Mem_Alloc(pool, size) q3l_alloc(pool, NULL, size)
#define Mem_Realloc(pool, data, size) q3l_alloc(pool, data, size)
#define Mem_Free(data) q3l_free(data)
static mempool_t *q3l_temppool = POOL_TEMP;
#define tempmempool q3l_temppool
#define Mem_ExpandableArray_NewArray X(q3l_NewArray)
#define Mem_ExpandableArray_FreeArray X(q3l_FreeArray)
#define Mem_ExpandableArray_AllocRecord X(q3l_AllocRecord)
#define Mem_ExpandableArray_IndexRange X(q3l_IndexRange)
#define Mem_ExpandableArray_RecordAtIndex X(q3l_RecordAtIndex)

// ---- the engine's state ----
static model_t q3l_world, q3l_submodels[1024];
static int q3l_numsubmodels;
static model_t *q3l_loadmodel;
#define loadmodel q3l_loadmodel
static client_static_t q3l_cls;
#define cls q3l_cls
static viddef_t q3l_vid;
#define vid q3l_vid
static float q3l_sin[320];
#define mod_md3_sin q3l_sin
#define CVARS \
	CVAR(developer_extra) CVAR(developer_loading) CVAR(mod_q3bsp_sRGBlightmaps) CVAR(mod_q3bsp_lightmapmergepower) \
	CVAR(mod_q3bsp_lightgrid_texture) CVAR(mod_q3bsp_nolightmaps) CVAR(mod_q3bsp_curves_subdivisions_maxvertices) \
	CVAR(mod_q3bsp_curves_subdivisions_tolerance) CVAR(mod_q3bsp_curves_subdivisions_mintess) \
	CVAR(mod_q3bsp_curves_subdivisions_maxtess) CVAR(r_subdivisions_maxvertices) CVAR(r_subdivisions_tolerance) \
	CVAR(r_subdivisions_mintess) CVAR(r_subdivisions_maxtess) CVAR(r_smoothnormals_areaweighting) CVAR(vid_sRGB) \
	CVAR(vid_sRGB_fallback) CVAR(mod_recalculatenodeboxes) CVAR(mod_bsp_portalize) \
	CVAR(gl_texturecompression_q3bsplightmaps) CVAR(gl_texturecompression_q3bspdeluxemaps)
#define developer_extra q3l_developer_extra
#define developer_loading q3l_developer_loading
#define mod_q3bsp_sRGBlightmaps q3l_mod_q3bsp_sRGBlightmaps
#define mod_q3bsp_lightmapmergepower q3l_mod_q3bsp_lightmapmergepower
#define mod_q3bsp_lightgrid_texture q3l_mod_q3bsp_lightgrid_texture
#define mod_q3bsp_nolightmaps q3l_mod_q3bsp_nolightmaps
#define mod_q3bsp_curves_subdivisions_maxvertices q3l_mod_q3bsp_curves_subdivisions_maxvertices
#define mod_q3bsp_curves_subdivisions_tolerance q3l_mod_q3bsp_curves_subdivisions_tolerance
#define mod_q3bsp_curves_subdivisions_mintess q3l_mod_q3bsp_curves_subdivisions_mintess
#define mod_q3bsp_curves_subdivisions_maxtess q3l_mod_q3bsp_curves_subdivisions_maxtess
#define r_subdivisions_maxvertices q3l_r_subdivisions_maxvertices
#define r_subdivisions_tolerance q3l_r_subdivisions_tolerance
#define r_subdivisions_mintess q3l_r_subdivisions_mintess
#define r_subdivisions_maxtess q3l_r_subdivisions_maxtess
#define r_smoothnormals_areaweighting q3l_r_smoothnormals_areaweighting
#define vid_sRGB q3l_vid_sRGB
#define vid_sRGB_fallback q3l_vid_sRGB_fallback
#define mod_recalculatenodeboxes q3l_mod_recalculatenodeboxes
#define mod_bsp_portalize q3l_mod_bsp_portalize
#define gl_texturecompression_q3bsplightmaps q3l_gl_texturecompression_q3bsplightmaps
#define gl_texturecompression_q3bspdeluxemaps q3l_gl_texturecompression_q3bspdeluxemaps
#define CVAR(name) static cvar_t name;
CVARS
#undef CVAR
#define CVAR_SET(name, v) (name.value = (v), name.integer = (int)(v))

static int q3l_keepalives;
#define CL_KeepaliveMessage(b) (q3l_keepalives++)

// ---- textures: numbers with a size ----
static int q3l_numtextures;
static int q3l_texturesizes[65536][2];
static rtexture_t *q3l_texture(int w, int h)
{
	if (++q3l_numtextures == 65536)
		abort();
	q3l_texturesizes[q3l_numtextures][0] = w;
	q3l_texturesizes[q3l_numtextures][1] = h;
	return (rtexture_t *)(size_t)q3l_numtextures;
}
static unsigned long long q3l_hash(const unsigned char *p, size_t n)
{
	unsigned long long h = 1469598103934665603ULL;
	while (n--)
		h = (h ^ *p++) * 1099511628211ULL;
	return h;
}
static rtexture_t *q3l_upload(const char *name, int w, int h, int d, const unsigned char *data, int type, int flags, int mip)
{
	if (q3l_set.dump)
		q3l_print("upload %s %ix%ix%i type %i flags %i mip %i: %llx\n", name, w, h, d, type, flags, mip, q3l_hash(data, (size_t)w * h * d * 4));
	return q3l_texture(w, h);
}
#define R_LoadTexture2D(pool, name, w, h, data, type, flags, mip, pal) q3l_upload(name, w, h, 1, data, type, flags, mip)
#define R_LoadTexture3D(pool, name, w, h, d, data, type, flags, mip, pal) q3l_upload(name, w, h, d, data, type, flags, mip)
#define R_TextureWidth(t) q3l_texturesizes[(size_t)(t)][0]
#define R_TextureHeight(t) q3l_texturesizes[(size_t)(t)][1]
#define R_AllocTexturePool() ((rtexturepool_t *)3)
#define r_texture_blanknormalmap ((rtexture_t *)(size_t)65535)
#undef image_width
#undef image_height
#define image_width q3l_image_width
#define image_height q3l_image_height
static int image_width, image_height;
static unsigned char *q3l_loadimage(const char *name)
{
	unsigned char *pixels;
	int i, n = atoi(name + strlen(name) - 4);
	if (n >= q3l_set.externals)
		return NULL;
	image_width = n == q3l_set.externals - 1 ? q3l_set.lastwidth : q3l_set.externalwidth;
	image_height = n == q3l_set.externals - 1 ? q3l_set.lastheight : q3l_set.externalheight;
	pixels = (unsigned char *)Mem_Alloc(tempmempool, image_width * image_height * 4);
	// (the second one is black if there are 3, as q3map2 may make it)
	for (i = 0;i < image_width * image_height * 4;i++)
		pixels[i] = q3l_set.externals == 3 && n == 1 ? (i & 3) == 3 ? 255 : 0 : (i * 7 + n * 31) ^ (i >> 5);
	return pixels;
}
#define loadimagepixelsbgra(name, a, b, c, d) q3l_loadimage(name)
static void q3l_stripextension(const char *in, char *out, size_t size)
{
	char *dot;
	q3l_strlcpy(out, in, size);
	if ((dot = strrchr(out, '.')))
		*dot = 0;
}
#define FS_StripExtension q3l_stripextension
#define Image_MakesRGBColorsFromLinear_Lightmap X(q3l_MakesRGB)

// what the shader of a texture is like depends on its name
static qbool q3l_shader(mempool_t *mempool, const char *modelname, texture_t *texture, const char *name, qbool warnmissing, qbool fallback, int defaulttexflags, int defaultmaterialflags)
{
	q3l_strlcpy(texture->name, name, sizeof(texture->name));
	texture->basematerialflags = strstr(name, "solid") ? defaultmaterialflags | MATERIALFLAG_MESHCOLLISIONS : defaultmaterialflags;
	texture->surfaceflags = texture->supercontents = -1;
	return true;
}
#define Mod_LoadTextureFromQ3Shader q3l_shader
static model_t *q3l_findname(const char *name, const char *parentname)
{
	model_t *m = &q3l_submodels[q3l_numsubmodels++];
	if (q3l_numsubmodels > 1024)
		abort();
	memset(m, 0, sizeof(*m));
	q3l_strlcpy(m->name, name, sizeof(m->name));
	return m;
}
#define Mod_FindName q3l_findname
#define Mod_SetDrawSkyAndWater(m) ((void)(m))
#define Mod_MakeSortedSurfaces(m) ((void)(m))
#define Mod_BuildVBOs() ((void)0)

// functions that are only pointed at
#define FN(n) ((void *)(size_t)(0x1000 + n))
#define Mod_CollisionBIH_TraceBox FN(1)
#define Mod_CollisionBIH_TraceBrush FN(2)
#define Mod_CollisionBIH_TraceLine FN(3)
#define Mod_CollisionBIH_TracePoint FN(4)
#define Mod_CollisionBIH_PointSuperContents FN(5)
#define Mod_Q3BSP_TraceLineOfSight FN(6)
#define Mod_BSP_GetPVS FN(7)
#define Mod_BSP_FatPVS FN(8)
#define Mod_BSP_BoxTouchingPVS FN(9)
#define Mod_BSP_BoxTouchingLeafPVS FN(10)
#define Mod_BSP_BoxTouchingVisibleLeafs FN(11)
#define Mod_BSP_FindBoxClusters FN(12)
#define Mod_Q3BSP_LightPoint FN(13)
#define Mod_BSP_FindNonSolidLocation FN(14)
#define Mod_BSP_PointInLeaf FN(15)
#define R_Mod_Draw FN(16)
#define R_Mod_DrawDepth FN(17)
#define R_Mod_DrawDebug FN(18)
#define R_Mod_DrawPrepass FN(19)
#define R_Mod_GetLightInfo FN(20)
#define R_Mod_CompileShadowMap FN(21)
#define R_Mod_DrawShadowMap FN(22)
#define R_Mod_DrawLight FN(23)

#define mod_base q3l_mod_base
static unsigned char *mod_base;
#define Mod_MakeCollisionBIH X(q3l_Mod_MakeCollisionBIH)
static int Mod_Q3BSP_SuperContentsFromNativeContents(int nativecontents);
static int Mod_Q3BSP_NativeContentsFromSuperContents(int supercontents);

// (parsing the entities is not part of this)
static void Mod_Q3BSP_LoadEntities(lump_t *l)
{
	VectorCopy(q3l_set.cellsize, loadmodel->brushq3.num_lightgrid_cellsize);
	loadmodel->brushq3.deluxemapping = q3l_set.deluxemapping != 0;
	loadmodel->brushq3.deluxemapping_modelspace = false;
}

@ENGINE@

// ---- the model as bytes that don't depend on addresses ----
static void q3l_dumptag(const char *name)
{
	q3l_put(&q3l_out->dump, "\n@", 2);
	q3l_put(&q3l_out->dump, name, strlen(name) + 1);
}
// a whole block with its pool and size
static void q3l_dumpblock(const char *name, const void *data)
{
	q3l_dumptag(name);
	if (!data)
		return;
	q3l_put(&q3l_out->dump, &q3l_block(data)->pool, 8);
	q3l_put(&q3l_out->dump, &q3l_block(data)->size, 8);
	q3l_put(&q3l_out->dump, data, q3l_block(data)->size);
}
#define BLOCK(e) q3l_dumpblock(#e, e)
// a pointer as the number of the element of an array, its end counts too
static void *q3l_index(const void *p, const void *base, size_t elementsize, int count)
{
	size_t o = (const char *)p - (const char *)base;
	if (!p)
		return NULL;
	if (o % elementsize == 0 && o / elementsize <= (size_t)count)
		return (void *)(o / elementsize + 1);
	return (void *)-1;
}
static void q3l_check1(void *p) { if (p == (void *)-1) { fprintf(stderr, "q3load test: stray pointer\n"); abort(); } }
#define INDEX(p, base, count) (q3l_ptr = q3l_index(p, base, sizeof(*(base)), count), q3l_check1(q3l_ptr), q3l_ptr)
static void *q3l_ptr;
static void *q3l_node(const model_t *m, const void *n)
{
	void *i = q3l_index(n, m->brush.data_nodes, sizeof(mnode_t), m->brush.num_nodes - 1);
	if (i != (void *)-1)
		return i;
	i = q3l_index(n, m->brush.data_leafs, sizeof(mleaf_t), (int)(q3l_block(m->brush.data_leafs)->size / sizeof(mleaf_t)) - 1);
	q3l_check1(i);
	return (void *)((size_t)i | 1u << 31);
}
#define PUT(v) q3l_put(&q3l_out->dump, &(v), sizeof(v))
static int q3l_count(const void *data, size_t size)
{
	return data ? (int)(q3l_block(data)->size / size) : 0;
}
#define COUNT(p) q3l_count(p, sizeof(*(p)))
static void q3l_dumpbih(const char *name, bih_t b)
{
	q3l_dumpblock(name, b.leafs);
	q3l_dumpblock("nodes", b.nodes);
	b.leafs = NULL;
	b.nodes = NULL;
	b.leafsort = b.leafsortscratch = NULL;
	PUT(b);
}
static void q3l_dumpmodel(model_t *m)
{
	int i, j, leafs;
	static model_t c;
	model_t *w = &q3l_world;
	q3l_dumptag(m->name);
	q3l_dumpbih("collision_bih", m->collision_bih);
	q3l_dumpbih("render_bih", m->render_bih);
	memcpy(&c, m, sizeof(c));
	if (m == w)
	{
		q3l_dumptag("textures");
		q3l_put(&q3l_out->dump, m->data_textures, m->num_textures * sizeof(texture_t));
		q3l_dumptag("surfaces");
		for (i = 0;i < COUNT(m->data_surfaces);i++)
		{
			msurface_t s;
			memcpy(&s, m->data_surfaces + i, sizeof(s));
			// (faces with an invalid type or texture: the C leaves NULL there and crashes if a model has the face)
			if (!s.texture && !s.num_vertices)
				s.texture = m->data_textures;
			s.texture = INDEX(s.texture, m->data_textures, m->num_textures);
			s.effect = INDEX(s.effect, m->brushq3.data_effects, m->brushq3.num_effects);
			PUT(s);
		}
		// its arrays are parts of one block
		BLOCK(m->surfmesh.data_vertex3f);
		if (!m->surfmesh.data_vertex3f)
			BLOCK(m->surfmesh.data_element3i);
		BLOCK(m->modelsurfaces_sorted);
		BLOCK(m->brush.data_planes);
		BLOCK(m->brush.data_leafbrushes);
		BLOCK(m->brush.data_leafsurfaces);
		BLOCK(m->brush.data_pvsclusters);
		BLOCK(m->brush.data_collisionvertex3f);
		BLOCK(m->brush.data_collisionelement3i);
		BLOCK(m->brushq3.data_models);
		BLOCK(m->brushq3.data_effects);
		BLOCK(m->brushq3.data_lightmaps);
		BLOCK(m->brushq3.data_deluxemaps);
		BLOCK(m->brushq3.data_lightgrid);
		BLOCK(m->brushq3.data_vertex3f);
		BLOCK(m->brushq3.data_element3i);
		q3l_dumptag("nodes");
		for (i = 0;i < COUNT(m->brush.data_nodes);i++)
		{
			mnode_t n;
			memcpy(&n, m->brush.data_nodes + i, sizeof(n));
			n.plane = INDEX(n.plane, m->brush.data_planes, m->brush.num_planes);
			n.parent = q3l_node(m, n.parent);
			// (the C leaves the nodes with a pointer to portals it has freed)
			n.portals = NULL;
			n.children[0] = q3l_node(m, n.children[0]);
			n.children[1] = q3l_node(m, n.children[1]);
			PUT(n);
		}
		q3l_dumptag("leafs");
		leafs = COUNT(m->brush.data_leafs);
		for (i = 0;i < leafs;i++)
		{
			mleaf_t n;
			memcpy(&n, m->brush.data_leafs + i, sizeof(n));
			n.plane = INDEX(n.plane, m->brush.data_planes, m->brush.num_planes);
			n.parent = q3l_node(m, n.parent);
			n.portals = INDEX(n.portals, m->brush.data_portals, m->brush.num_portals);
			// (a negative count is let through by both, with any start; everything that uses these loops up to the count)
			if (n.numleafsurfaces < 0)
				n.firstleafsurface = NULL;
			if (n.numleafbrushes < 0)
				n.firstleafbrush = NULL;
			n.firstleafsurface = INDEX(n.firstleafsurface, m->brush.data_leafsurfaces, m->brush.num_leafsurfaces);
			n.firstleafbrush = INDEX(n.firstleafbrush, m->brush.data_leafbrushes, m->brush.num_leafbrushes);
			PUT(n);
		}
		q3l_dumptag("portals");
		PUT(m->brush.num_portals);
		for (i = 0;i < COUNT(m->brush.data_portals) && i < m->brush.num_portals;i++)
		{
			mportal_t p;
			memcpy(&p, m->brush.data_portals + i, sizeof(p));
			p.next = INDEX(p.next, m->brush.data_portals, m->brush.num_portals);
			p.here = INDEX(p.here, m->brush.data_leafs, leafs);
			p.past = INDEX(p.past, m->brush.data_leafs, leafs);
			p.points = INDEX(p.points, m->brush.data_portalpoints, m->brush.num_portalpoints);
			PUT(p);
		}
		q3l_dumptag("portalpoints");
		q3l_put(&q3l_out->dump, m->brush.data_portalpoints, m->brush.num_portalpoints * sizeof(mvertex_t));
		if (m->brush.data_portals)
			PUT(q3l_block(m->brush.data_portals)->size);
		q3l_dumptag("brushsides");
		for (i = 0;i < COUNT(m->brush.data_brushsides);i++)
		{
			q3mbrushside_t s;
			memcpy(&s, m->brush.data_brushsides + i, sizeof(s));
			s.plane = INDEX(s.plane, m->brush.data_planes, m->brush.num_planes);
			s.texture = INDEX(s.texture, m->data_textures, m->num_textures);
			PUT(s);
		}
		q3l_dumptag("brushes");
		for (i = 0;i < COUNT(m->brush.data_brushes);i++)
		{
			q3mbrush_t b;
			colbrushf_t *f = m->brush.data_brushes[i].colbrushf, g;
			memcpy(&b, m->brush.data_brushes + i, sizeof(b));
			b.colbrushf = NULL;
			if (b.numbrushsides < 0)
				b.firstbrushside = NULL;
			b.firstbrushside = INDEX(b.firstbrushside, m->brush.data_brushsides, m->brush.num_brushsides);
			b.texture = INDEX(b.texture, m->data_textures, m->num_textures);
			PUT(b);
			if (!f)
				continue;
			PUT(q3l_block(f)->pool);
			PUT(q3l_block(f)->size);
			memcpy(&g, f, sizeof(g));
			g.planes = NULL;
			g.edgedirs = g.points = NULL;
			g.elements = NULL;
			g.texture = INDEX(g.texture, m->data_textures, m->num_textures);
			PUT(g);
			for (j = 0;j < f->numplanes;j++)
			{
				colplanef_t p;
				memcpy(&p, f->planes + j, sizeof(p));
				p.texture = INDEX(p.texture, m->data_textures, m->num_textures);
				PUT(p);
			}
			q3l_put(&q3l_out->dump, f->points, f->numpoints * sizeof(*f->points));
			q3l_put(&q3l_out->dump, f->edgedirs, f->numedgedirs * sizeof(*f->edgedirs));
			q3l_put(&q3l_out->dump, f->elements, f->numtriangles * sizeof(int[3]));
		}
		// where in the block the arrays are, and which are there
#define OFFSET(p) c.surfmesh.p = (void *)(m->surfmesh.p ? (char *)m->surfmesh.p - (char *)(m->surfmesh.data_vertex3f ? m->surfmesh.data_vertex3f : (float *)m->surfmesh.data_element3i) + 1 : 0)
		OFFSET(data_element3i);
		OFFSET(data_vertex3f);
		OFFSET(data_svector3f);
		OFFSET(data_tvector3f);
		OFFSET(data_normal3f);
		OFFSET(data_texcoordtexture2f);
		OFFSET(data_texcoordlightmap2f);
		OFFSET(data_lightmapcolor4f);
		OFFSET(data_element3s);
	}
	else
	{
		// same arrays as the whole map
#define SAME(p) if (m->p != w->p) { fprintf(stderr, "q3load test: submodel differs in " #p "\n"); abort(); }
		SAME(data_surfaces) SAME(data_textures) SAME(surfmesh.data_vertex3f) SAME(brush.data_nodes) SAME(brush.data_leafs)
		memset(&c.surfmesh, 0, sizeof(c.surfmesh));
	}
	// everything else in model_t as it is, without the pointers dumped above
#define NONE(p) c.p = NULL;
	memset(&c.collision_bih, 0, sizeof(c.collision_bih));
	memset(&c.render_bih, 0, sizeof(c.render_bih));
	NONE(modeldatatypestring) NONE(modelsurfaces_sorted) NONE(data_surfaces) NONE(data_textures) NONE(brush.entities)
	NONE(brush.submodels) NONE(brush.data_planes) NONE(brush.data_nodes) NONE(brush.data_leafs) NONE(brush.data_leafbrushes)
	NONE(brush.data_leafsurfaces) NONE(brush.data_portals) NONE(brush.data_portalpoints) NONE(brush.data_brushes)
	NONE(brush.data_brushsides) NONE(brush.data_pvsclusters) NONE(brush.data_collisionvertex3f) NONE(brush.data_collisionelement3i)
	NONE(brush.parentmodel) NONE(brush.SuperContentsFromNativeContents) NONE(brush.NativeContentsFromSuperContents)
	NONE(brushq3.data_models) NONE(brushq3.data_effects) NONE(brushq3.data_lightmaps) NONE(brushq3.data_deluxemaps) NONE(brushq3.data_lightgrid)
	NONE(brushq3.data_vertex3f) NONE(brushq3.data_normal3f) NONE(brushq3.data_texcoordtexture2f) NONE(brushq3.data_texcoordlightmap2f)
	NONE(brushq3.data_color4f) NONE(brushq3.data_element3i)
	if ((m->brush.parentmodel != NULL) != (m != w))
		abort();
	q3l_dumptag("model_t");
	PUT(c);
}

void X(q3load_free)(q3l_output_t *o)
{
	free(o->log.data);
	free(o->dump.data);
	memset(o, 0, sizeof(*o));
}

/// loads a map; false if that ended in Host_Error
qbool X(q3load)(const unsigned char *file, size_t size, const q3l_settings_t *set, q3l_output_t *out)
{
	volatile qbool ok = false;
	int i, temporary = 0;
	unsigned char *volatile copy = NULL;
	struct timespec a, b;
	q3l_set = *set;
	q3l_out = out;
	for (i = 0;i < 320;i++)
		q3l_sin[i] = sin(i * M_PI * 2.0 / 256.0);
	// exactly as large as the file, in case something looks at memory behind it (the engine puts one 0 there)
	copy = (unsigned char *)malloc(size + 1);
	memcpy(copy, file, size);
	copy[size] = 0;
	memset(&q3l_world, 0, sizeof(q3l_world));
	q3l_strlcpy(q3l_world.name, "maps/test.bsp", sizeof(q3l_world.name));
	q3l_world.mempool = POOL_MODEL;
	q3l_world.lightmapscale = 1;
	loadmodel = &q3l_world;
	q3l_numsubmodels = q3l_numtextures = q3l_keepalives = 0;
	cls.state = set->dedicated ? ca_dedicated : ca_disconnected;
	vid.sRGB3D = set->srgb3d;
	vid.maxtexturesize_2d = set->maxtexturesize;
	CVAR_SET(developer_extra, set->developer);
	CVAR_SET(developer_loading, set->developer);
	CVAR_SET(mod_q3bsp_sRGBlightmaps, set->srgblightmaps);
	CVAR_SET(vid_sRGB, set->srgb);
	CVAR_SET(vid_sRGB_fallback, set->srgbfallback);
	CVAR_SET(r_smoothnormals_areaweighting, set->areaweighting);
	CVAR_SET(mod_q3bsp_lightmapmergepower, set->mergepower);
	CVAR_SET(mod_q3bsp_lightgrid_texture, set->lightgridtexture);
	CVAR_SET(mod_recalculatenodeboxes, set->recalculatenodeboxes);
	CVAR_SET(mod_bsp_portalize, set->portalize);
	CVAR_SET(mod_q3bsp_nolightmaps, set->nolightmaps);
	CVAR_SET(gl_texturecompression_q3bsplightmaps, set->compress & 1);
	CVAR_SET(gl_texturecompression_q3bspdeluxemaps, set->compress >> 1);
	CVAR_SET(r_subdivisions_maxvertices, set->maxvertices);
	CVAR_SET(mod_q3bsp_curves_subdivisions_maxvertices, set->collisionmaxvertices);
	CVAR_SET(r_subdivisions_tolerance, set->tolerance);
	CVAR_SET(r_subdivisions_mintess, set->mintess);
	CVAR_SET(r_subdivisions_maxtess, set->maxtess);
	CVAR_SET(mod_q3bsp_curves_subdivisions_tolerance, set->collisiontolerance);
	CVAR_SET(mod_q3bsp_curves_subdivisions_mintess, set->collisionmintess);
	CVAR_SET(mod_q3bsp_curves_subdivisions_maxtess, set->collisionmaxtess);
	clock_gettime(CLOCK_MONOTONIC, &a);
	if (!setjmp(q3l_error))
	{
		Mod_Q3BSP_Load(&q3l_world, copy, copy + size);
		ok = true;
	}
	clock_gettime(CLOCK_MONOTONIC, &b);
	out->seconds = (b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) * 1e-9;
	if (ok && set->dump)
	{
		q3l_block_t *m;
		for (m = q3l_blocks.next;m != &q3l_blocks;m = m->next)
			temporary += m->pool != POOL_MODEL;
		q3l_print("%i temporary blocks left\n", temporary);
		q3l_print("%i keepalives\n", q3l_keepalives);
		q3l_dumpmodel(&q3l_world);
		for (i = 0;i < q3l_numsubmodels;i++)
			q3l_dumpmodel(&q3l_submodels[i]);
		q3l_dumptag("header");
		q3l_put(&out->dump, copy, sizeof(q3dheader_t));
	}
	while (q3l_blocks.next != &q3l_blocks)
		q3l_free(q3l_blocks.next + 1);
	free(copy);
	return ok;
}
