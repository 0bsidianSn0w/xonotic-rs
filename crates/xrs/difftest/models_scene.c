// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The engine around the slices of model_shared.c that difftest/models.rs cuts out: memory, files and loaders that make
// up their answers from a seed. Everything the slices call goes to a log. It is compiled into the original C and into
// the port, which run one after the other in the same memory (the arena), so that their pointers can be compared.

typedef struct test_result_s
{
	size_t words; // of the log
	size_t used; // bytes of the arena
	uint64_t counts[16]; // how often interesting things happened
}
test_result_t;

static unsigned char *arena;
static size_t arena_used, arena_max;
static uint64_t *test_log;
static size_t log_used, log_max;
static qbool fast; // for benchmarks: no log
static uint64_t counts[16];

// random numbers, one series for the scene and one for what the engine's functions answer
static uint64_t rng, rng2;
static uint32_t rnd(uint32_t n)
{
	rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17;
	return (uint32_t)((rng * 0x2545F4914F6CDD1Dull) >> 32) % n;
}
static uint32_t rnd2(uint32_t n)
{
	rng2 ^= rng2 << 13; rng2 ^= rng2 >> 7; rng2 ^= rng2 << 17;
	return (uint32_t)((rng2 * 0x2545F4914F6CDD1Dull) >> 32) % n;
}
#define CHANCE(percent) (rnd(100) < (percent))
#define CHANCE2(percent) (rnd2(100) < (percent))
#define COUNT(a) ((int)(sizeof(a) / sizeof((a)[0])))

// the log: pairs of what and value
static void put(uint64_t what, uint64_t value)
{
	if (fast) return;
	if (log_used + 2 > log_max) abort();
	test_log[log_used++] = what;
	test_log[log_used++] = value;
}
#define TAG(a, b) ((uint64_t)(a)[0] | (uint64_t)(a)[1] << 8 | (uint64_t)(a)[2] << 16 | (uint64_t)(a)[3] << 24 | (uint64_t)(b) << 32)
static uint64_t ptr(const void *p)
{
	const unsigned char *b = (const unsigned char *)p;
	if (!p) return 0;
	if (b >= arena && b < arena + arena_max) return (1ull << 40) + (b - arena);
	return (uint64_t)(size_t)p; // handles
}
static uint64_t hash(const void *data, size_t size)
{
	const unsigned char *b = (const unsigned char *)data;
	uint64_t h = size;
	while (size--) h = (h ^ *b++) * 0x100000001B3ull;
	return h;
}
static uint64_t text(const char *s) { return s ? hash(s, strlen(s)) : 0; }
static uint32_t fbits(float f) { uint32_t u; memcpy(&u, &f, 4); return f != f ? 0x7fc00000 : u; }

// The engine's memory. Each block is new, freed ones are overwritten. The header says what belongs to which pool.
typedef struct block_s { size_t size; mempool_t *pool; struct block_s *next; size_t freed; char pad[32]; } block_t;
static void *test_alloc(size_t size)
{
	void *p;
	size = (size + 63) & ~(size_t)63;
	if (arena_used + size > arena_max) abort();
	p = arena + arena_used;
	arena_used += size;
	return p;
}
static block_t *blocks;
static qbool outside; // for code whose memory is not comparable: allocations are not in the arena, nor in the log
static int alive;
static block_t *header(void *data) { block_t *b = (block_t *)data - 1; if (b->freed) abort(); return b; }
static void release(block_t *b) { b->freed = 1; b->pool->totalsize -= b->size; if (!fast) memset(b + 1, 0xDD, b->size); }
void _Mem_Free(void *data, const char *filename, int fileline)
{
	if (!data) abort();
	if (outside) { header(data); alive--; free((block_t *)data - 1); return; }
	put(TAG("free", 0), ptr(data));
	release(header(data));
}
void *_Mem_Alloc(mempool_t *pool, void *data, size_t size, size_t alignment, const char *filename, int fileline)
{
	block_t *b;
	if (outside) { if (data) abort(); if (!size) return NULL; b = (block_t *)calloc(1, sizeof(*b) + size); b->size = size; alive++; return b + 1; }
	if (!size) { put(TAG("nul ", 0), ptr(data)); if (data) release(header(data)); return NULL; }
	if (!pool) abort();
	put(TAG("allo", 0), ptr(pool)); put(TAG("allo", 1), size); put(TAG("allo", 2), ptr(data));
	b = (block_t *)test_alloc(sizeof(*b) + size);
	b->size = size; b->freed = 0; b->pool = pool; b->next = blocks; blocks = b;
	pool->totalsize += size;
	if (data) { memcpy(b + 1, data, min(size, header(data)->size)); release(header(data)); }
	return b + 1;
}
static size_t test_memsize(void *data) { return header(data)->size; }
mempool_t *_Mem_AllocPool(const char *name, unsigned flags, mempool_t *parent, const char *filename, int fileline)
{
	put(TAG("pool", 0), text(name));
	return (mempool_t *)test_alloc(sizeof(mempool_t));
}
void _Mem_FreePool(mempool_t **pool, const char *filename, int fileline)
{
	block_t *b;
	put(TAG("fpoo", 0), ptr(*pool));
	if (!*pool) return;
	for (b = blocks;b;b = b->next) if (b->pool == *pool && !b->freed) release(b);
	*pool = NULL;
}
#undef Mem_Size
#define Mem_Size test_memsize

// text
static int cut;
#undef vsnprintf
#undef snprintf
void Con_Print(const char *s) { put(TAG("prin", 0), text(s)); }
#define FORMATTED char s[4096]; va_list args; va_start(args, fmt); vsnprintf(s, sizeof(s), fmt, args); va_end(args);
void Con_Printf(const char *fmt, ...) { FORMATTED put(TAG("prin", 1), text(s)); }
void Con_DPrintf(const char *fmt, ...) { FORMATTED put(TAG("prin", 2), text(s)); }
void Host_Error(const char *fmt, ...) { abort(); }
void Sys_Error(const char *fmt, ...) { abort(); }
int dpsnprintf(char *buffer, size_t size, const char *fmt, ...)
{
	va_list args;
	int n;
	va_start(args, fmt); n = vsnprintf(buffer, size, fmt, args); va_end(args);
	if (n < 0 || (size_t)n >= size) { buffer[size - 1] = 0; return -1; }
	return n;
}
char *va(char *buf, size_t buflen, const char *fmt, ...) { va_list args; va_start(args, fmt); vsnprintf(buf, buflen, fmt, args); va_end(args); return buf; }
void xrs_vmstr_truncated(const char *func, size_t size, const char *dst) { if (strstr(func, "_Mod_")) func = strstr(func, "_Mod_") + 1; /* renamed functions */ put(TAG("trun", 0), text(func)); put(TAG("trun", 1), size); put(TAG("trun", 2), text(dst)); cut++; }
size_t dp__strlcpy(char *dst, const char *src, size_t size, const char *func, unsigned line)
{
	size_t len = strlen(src);
	if (len < size) memcpy(dst, src, len + 1);
	else { memcpy(dst, src, size - 1); dst[size - 1] = 0; xrs_vmstr_truncated(func, size, dst); }
	return len;
}
// THE COMMON PART
enum { N_LOAD, N_UNLOAD, N_FOUND, N_PURGED, N_CHANGED, N_SUBMODEL, N_TANGENTS, N_FULL, N_WELDED, N_COLLISION, N_VBO, N_TEXTURES, N_BATCHED, N_GROUPS, N_LONG, N_PARANOID };
// variables of the engine
mempool_t *tempmempool;
client_state_t cl;
client_static_t cls;
qbool vid_opened;
cvar_t cl_stainmaps_clearonload, developer_loading, developer_extra, gl_paranoid, mod_noshader_default_offsetmapping;
static void set(cvar_t *c, float value) { c->value = value; c->integer = (int)value; }

void SCR_PushLoadingScreen(const char *msg, float len) { put(TAG("push", 0), text(msg)); put(TAG("push", 1), fbits(len)); }
void SCR_PopLoadingScreen(qbool redraw) { put(TAG("popl", 0), redraw); }
void CL_KeepaliveMessage(qbool read) { put(TAG("keep", 0), read); }
void CL_StartVideo(void) { put(TAG("vide", 0), 0); vid_opened = true; }

// files: what is in one follows from its name and its version
static int version;
static qbool nofiles;
unsigned short CRC_Block(const unsigned char *data, size_t size) { return (unsigned short)(hash(data, size) >> 7); }
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet, fs_offset_t *size)
{
	static const char *const headers[] = {"IDPO", "IDP2", "\035", "INTERQUAKEMODEL", "what?", "IDP"};
	uint64_t h = text(path) * 0x2545F4914F6CDD1Dull;
	unsigned char *data;
	put(TAG("load", quiet), text(path));
	if (nofiles || (h >> 40) % 8 == 0 || (strstr(path, ".framegroups") && (h >> 40) % 2)) return NULL;
	*size = 20 + (h >> 45) % 50;
	data = (unsigned char *)_Mem_Alloc(pool, NULL, *size + 1, 16, "", 0);
	memset(data, 'a' + (h >> 33) % 4 + version % 3, *size);
	memcpy(data, headers[(h >> 50) % 6], strlen(headers[(h >> 50) % 6]) + 1);
	return data;
}
qbool FS_WriteFile(const char *filename, const void *data, fs_offset_t len) { put(TAG("writ", 0), text(filename)); put(TAG("writ", 1), hash(data, len)); return true; }
const char *FS_FileExtension(const char *in) { const char *dot = strrchr(in, '.'), *slash = strrchr(in, '/'); return !dot || (slash && dot < slash) ? "" : dot + 1; }
void FS_StripExtension(const char *in, char *out, size_t size)
{
	size_t n = min(strlen(in), size - 1);
	char *dot;
	memcpy(out, in, n); out[n] = 0;
	dot = strrchr(out, '.');
	if (dot && !strchr(dot, '/')) *dot = 0;
}

// drawing
r_meshbuffer_t *R_Mesh_CreateMeshBuffer(const void *data, size_t size, const char *name, qbool isindexbuffer, qbool isuniformbuffer, qbool isdynamic, qbool isindex16)
{
	r_meshbuffer_t *b;
	if (fast) return NULL;
	b = (r_meshbuffer_t *)test_alloc(sizeof(*b));
	put(TAG("buff", 0), hash(data, size)); put(TAG("buff", 1), text(name)); put(TAG("buff", 2), isindexbuffer | isuniformbuffer << 1 | isdynamic << 2 | isindex16 << 3);
	b->isdynamic = rnd2(5) == 0;
	counts[N_VBO]++;
	return b;
}
void R_Mesh_DestroyMeshBuffer(r_meshbuffer_t *b) { put(TAG("dbuf", 0), ptr(b)); }
void R_SkinFrame_MarkUsed(skinframe_t *s) { put(TAG("mark", 0), ptr(s)); }
void R_SkinFrame_PurgeSkinFrame(skinframe_t *s) { put(TAG("purg", 0), ptr(s)); }
rtexturepool_t *R_AllocTexturePool(void) { return (rtexturepool_t *)test_alloc(8); }
void R_FreeTexturePool(rtexturepool_t **pool) { put(TAG("ftex", 0), ptr(*pool)); *pool = NULL; }
void R_Mod_Draw(entity_render_t *ent) { }
void R_Mod_DrawSky(entity_render_t *ent) { }
void R_Mod_DrawAddWaterPlanes(entity_render_t *ent) { }
void R_Mod_DrawDepth(entity_render_t *ent) { }
void R_Mod_DrawDebug(entity_render_t *ent) { }
void R_Mod_DrawPrepass(entity_render_t *ent) { }
void R_Mod_GetLightInfo(entity_render_t *ent, vec3_t relativelightorigin, float lightradius, vec3_t outmins, vec3_t outmaxs, int *outleaflist, unsigned char *outleafpvs, int *outnumleafspointer, int *outsurfacelist, unsigned char *outsurfacepvs, int *outnumsurfacespointer, unsigned char *outshadowtrispvs, unsigned char *outlighttrispvs, unsigned char *visitingleafpvs, int numfrustumplanes, const mplane_t *frustumplanes, qbool noocclusion) { }
void R_Mod_DrawShadowMap(int side, entity_render_t *ent, const vec3_t relativelightorigin, const vec3_t relativelightdirection, float lightradius, int modelnumsurfaces, const int *modelsurfacelist, const unsigned char *surfacesides, const vec3_t lightmins, const vec3_t lightmaxs) { }
void R_Mod_DrawLight(entity_render_t *ent, int numsurfaces, const int *surfacelist, const unsigned char *lighttrispvs) { }

// the rest of model_shared.c
model_t *loadmodel;
static memexpandablearray_t models;
static mempool_t *q3shaders_mem, *mod_mempool;
void Mod_LoadQ3Shaders(void) { put(TAG("shad", 0), 0); q3shaders_mem = tempmempool; }
void Mod_FreeQ3Shaders(void) { put(TAG("shad", 1), 0); q3shaders_mem = NULL; }
void Mod_Skeletal_FreeBuffers(void) { put(TAG("skel", 0), 0); }
static void Mod_FrameGroupify(model_t *mod, const char *buf) { put(TAG("grou", 0), text(buf)); counts[N_GROUPS]++; }
qbool Mod_ValidateElements(int *element3i, unsigned short *element3s, int numtriangles, int firstvertex, int numvertices, const char *filename, int fileline) { put(TAG("vali", 0), numvertices); return true; }
static void Mod_Decompile_OBJ(model_t *model, const char *filename, const char *mtlfilename, const char *originalfilename) { put(TAG("obj ", 0), text(filename)); put(TAG("obj ", 1), text(mtlfilename)); put(TAG("obj ", 2), text(originalfilename)); }
static void Mod_Decompile_SMD(model_t *model, const char *filename, int firstpose, int numposes, qbool triangles) { put(TAG("smd ", 0), text(filename)); put(TAG("smd ", 1), firstpose); put(TAG("smd ", 2), numposes); put(TAG("smd ", 3), triangles); }
static skinframe_t *anyskinframe(void)
{
	skinframe_t *s = (skinframe_t *)test_alloc(sizeof(*s));
	s->base = CHANCE2(70) ? (rtexture_t *)5 : NULL;
	return s;
}
texture_shaderpass_t *Mod_CreateShaderPass(mempool_t *pool, skinframe_t *skinframe)
{
	texture_shaderpass_t *pass = (texture_shaderpass_t *)Mem_Alloc(pool, sizeof(*pass));
	int i;
	pass->numframes = 1 + rnd2(4);
	pass->skinframes[0] = skinframe;
	for (i = 1;i < pass->numframes;i++) pass->skinframes[i] = CHANCE2(80) ? anyskinframe() : NULL;
	if (CHANCE2(10)) pass->tcgen.tcgen = Q3TCGEN_ENVIRONMENT;
	return pass;
}
static void anytexture(mempool_t *pool, texture_t *t)
{
	static const char *const names[] = {"collision", "collisionconvex", "collision2", "wall", "", "textures/sky"};
	int i;
	if (!t->name[0]) dp_strlcpy(t->name, names[rnd2(20) ? 2 + rnd2(4) : rnd2(2)], sizeof(t->name));
	t->supercontents = rnd2(3) ? SUPERCONTENTS_SOLID | rnd2(4) << 1 : rnd2(4) << 1;
	t->basematerialflags = MATERIALFLAG_WALL | (CHANCE2(8) ? MATERIALFLAG_SKY : 0) | (CHANCE2(4) ? MATERIALFLAG_WATERSHADER : 0) | (CHANCE2(4) ? MATERIALFLAG_REFRACTION : 0) | (CHANCE2(4) ? MATERIALFLAG_REFLECTION : 0) | (CHANCE2(4) ? MATERIALFLAG_CAMERA : 0);
	if (CHANCE2(70)) for (i = 0;i < Q3SHADER_MAXLAYERS;i++) if (CHANCE2(30)) t->shaderpasses[i] = Mod_CreateShaderPass(pool, anyskinframe());
	t->materialshaderpass = t->shaderpasses[rnd2(Q3SHADER_MAXLAYERS)];
	if (CHANCE2(20)) for (i = 0;i < Q3MAXDEFORMS;i++) if (CHANCE2(30)) t->deforms[i].deform = (q3deform_t)rnd2(9);
}
static int texturesloaded;
qbool Mod_LoadTextureFromQ3Shader(mempool_t *mempool, const char *modelname, texture_t *texture, const char *name, qbool warnmissing, qbool fallback, int defaulttexflags, int defaultmaterialflags)
{
	put(TAG("text", 0), text(modelname)); put(TAG("text", 1), text(name)); put(TAG("text", 2), warnmissing | fallback << 1); put(TAG("text", 3), defaulttexflags); put(TAG("text", 4), defaultmaterialflags); put(TAG("text", 5), ptr(texture));
	memset(texture, 0, sizeof(*texture));
	dp_strlcpy(texture->name, name, sizeof(texture->name));
	if (!fast) anytexture(mempool, texture);
	else texture->basematerialflags = MATERIALFLAG_WALL;
	texturesloaded++;
	return true;
}

model_t *Mod_FindName(const char *name, const char *parentname);
/// makes up a model in place of all loaders
static void anymodel(model_t *mod, void *buffer, void *bufferend)
{
	mempool_t *pool = mod->mempool;
	surfmesh_t *mesh = &mod->surfmesh;
	int i, n;
	put(TAG("LOAD", 0), hash(buffer, (char *)bufferend - (char *)buffer)); put(TAG("LOAD", 1), ptr(loadmodel));
	counts[N_LOAD]++;
	mod->modeldatatypestring = "test";
	mod->texturepool = R_AllocTexturePool();
	mod->num_textures = rnd2(6);
	mod->data_textures = (texture_t *)Mem_Alloc(pool, mod->num_textures * sizeof(texture_t));
	for (i = 0;i < mod->num_textures;i++) anytexture(pool, mod->data_textures + i);
	mesh->num_vertices = CHANCE2(10) ? 0 : 3 + rnd2(60);
	n = mesh->num_vertices;
	if (n)
	{
		mesh->data_vertex3f = (float *)Mem_Alloc(pool, n * 12);
		for (i = 0;i < n * 3;i++) mesh->data_vertex3f[i] = (int)rnd2(9) - 4;
		if (CHANCE2(80)) mesh->data_svector3f = (float *)Mem_Alloc(pool, n * 12);
		if (CHANCE2(80)) mesh->data_tvector3f = (float *)Mem_Alloc(pool, n * 12);
		if (CHANCE2(80)) mesh->data_normal3f = (float *)Mem_Alloc(pool, n * 12);
		if (CHANCE2(80)) mesh->data_texcoordtexture2f = (float *)Mem_Alloc(pool, n * 8);
		if (CHANCE2(50)) mesh->data_texcoordlightmap2f = (float *)Mem_Alloc(pool, n * 8);
		if (CHANCE2(50)) mesh->data_lightmapcolor4f = (float *)Mem_Alloc(pool, n * 16);
		if (CHANCE2(50)) mesh->data_skeletalindex4ub = (unsigned char *)Mem_Alloc(pool, n * 4);
		if (CHANCE2(50)) mesh->data_skeletalweight4ub = (unsigned char *)Mem_Alloc(pool, n * 4);
		if (mesh->data_normal3f) mesh->data_normal3f[n] = 1;
		if (mesh->data_skeletalweight4ub) mesh->data_skeletalweight4ub[n] = 77;
		if (CHANCE2(10)) mesh->data_vertex3f_vertexbuffer = R_Mesh_CreateMeshBuffer("", 1, "early", false, false, false, false);
	}
	mod->num_surfaces = n && mod->num_textures ? rnd2(30) : 0;
	mesh->num_triangles = mod->num_surfaces * 4;
	mesh->data_element3i = (int *)Mem_Alloc(pool, mesh->num_triangles * 12);
	if (CHANCE2(80)) mesh->data_element3s = (unsigned short *)Mem_Alloc(pool, mesh->num_triangles * 6);
	for (i = 0;i < mesh->num_triangles * 3;i++)
	{
		mesh->data_element3i[i] = rnd2(n);
		if (mesh->data_element3s) mesh->data_element3s[i] = mesh->data_element3i[i] + (rnd2(50) == 0);
	}
	mod->data_surfaces = (msurface_t *)Mem_Alloc(pool, mod->num_surfaces * sizeof(msurface_t));
	if (CHANCE2(50)) mod->brushq1.lightmapupdateflags = (unsigned char *)Mem_Alloc(pool, max(1, mod->num_surfaces) * sizeof(*mod->brushq1.lightmapupdateflags));
	for (i = 0;i < mod->num_surfaces;i++)
	{
		msurface_t *s = mod->data_surfaces + i;
		s->texture = mod->data_textures + rnd2(mod->num_textures);
		s->effect = (q3deffect_t *)(size_t)(rnd2(3) * 64);
		s->lightmaptexture = (rtexture_t *)(size_t)(rnd2(3) * 64);
		s->num_firsttriangle = i * 4; s->num_triangles = rnd2(5);
		if (mod->brushq1.lightmapupdateflags && CHANCE2(70))
		{
			s->lightmapinfo = (msurface_lightmapinfo_t *)Mem_Alloc(pool, sizeof(*s->lightmapinfo));
			s->lightmapinfo->extents[0] = rnd2(80); s->lightmapinfo->extents[1] = rnd2(80);
			if (CHANCE2(80)) s->lightmapinfo->stainsamples = (unsigned char *)Mem_Alloc(pool, 3 * 36 + 1);
		}
	}
	mod->submodelsurfaces_end = mod->num_surfaces;
	mod->brush.solidskyskinframe = CHANCE2(20) ? anyskinframe() : NULL;
	mod->brush.alphaskyskinframe = CHANCE2(20) ? anyskinframe() : NULL;
	if (CHANCE2(30))
	{
		// submodels as in a map
		char name[16];
		n = mod->brush.numsubmodels = 1 + rnd2(20);
		mod->brush.submodels = (model_t **)Mem_Alloc(pool, n * sizeof(model_t *));
		for (i = 0;i < n;i++)
		{
			model_t *sub = mod;
			if (i) { snprintf(name, sizeof(name), "*%d", i); sub = Mod_FindName(name, mod->name); *sub = *mod; dp_strlcpy(sub->name, name, sizeof(sub->name)); sub->mempool = NULL; sub->texturepool = NULL; sub->brush.parentmodel = mod; sub->brush.numsubmodels = 0; sub->brush.submodel = i; sub->loaded = true; counts[N_SUBMODEL]++; }
			mod->brush.submodels[i] = sub;
			sub->submodelsurfaces_start = mod->num_surfaces * i / n;
			sub->submodelsurfaces_end = mod->num_surfaces * (i + 1) / n;
		}
	}
	else if (CHANCE2(60))
	{
		// frames as in a skeletal model
		static const char *const names[] = {"run", "run_", "die1_", "", "walk", "pain12x"};
		mod->num_bones = rnd2(3);
		mod->num_poses = 200;
		mod->numframes = 1 + rnd2(CHANCE2(3) ? 1500 : 12);
		mod->animscenes = (animscene_t *)Mem_Alloc(pool, mod->numframes * sizeof(animscene_t));
		for (i = 0;i < mod->numframes;i++)
		{
			animscene_t *a = mod->animscenes + i;
			snprintf(a->name, sizeof(a->name), rnd2(4) ? "%s%d" : "%s", names[rnd2(3) ? 0 : rnd2(6)], rnd2(200));
			a->firstframe = rnd2(200); a->framecount = 1 + (rnd2(5) ? 0 : rnd2(9)); a->framerate = rnd2(300) * 0.1f; a->loop = rnd2(2);
		}
	}
}
static modloader_t loader[] =
{
	{"obj", NULL, 0, anymodel}, {NULL, "IDPO", 4, anymodel}, {NULL, "IDP2", 4, anymodel}, {NULL, "\035", 1, anymodel}, {NULL, "INTERQUAKEMODEL", 16, anymodel}, {"map", NULL, 0, anymodel}, {NULL, NULL, 0, NULL}
};

// THE SLICES
static const char *const modelnames[] = {"null", "maps/a.bsp", "maps/b.bsp", "models/a.obj", "models/b.md3", "models/c.OBJ", "x.map", "models/d.iqm", "models/e", "models/f.md2", "models/g.md2", "models.x/h",
	"models/a/very/long/name/that/does/not/fit/into/the/record/of/a/model/because/it/has/more/than/one/hundred/and/twenty/seven/characters.mdl"};
static const char *anyname(void) { return modelnames[rnd(COUNT(modelnames))]; }
static model_t *meshmodel, *anyloaded;
static void any(model_t *mod, qbool loaded)
{
	int i, n = (int)Mem_ExpandableArray_IndexRange(&models), k = rnd(max(1, n));
	(void)mod;
	anyloaded = NULL;
	for (i = 0;i < n;i++)
	{
		model_t *m = (model_t *)Mem_ExpandableArray_RecordAtIndex(&models, (i + k) % n);
		if (m && m->name[0] && m->mempool && (!loaded || m->num_surfaces)) { anyloaded = m; return; }
	}
}
static float component(void) { static const float odd[] = {0, -0.0f, 1e30f, -1e30f, 1e10f, 0.1f, NAN, 65536}; return rnd(12) ? (int)rnd(7) - 3 : odd[rnd(COUNT(odd))]; }

static void shadowmesh(void)
{
	float vertices[64 * 3], mins[3], maxs[3], center[3], radius;
	int elements[40 * 3], i, k, triangles = 1 + rnd(40), room = triangles - (CHANCE(20) ? (int)rnd(triangles) : 0);
	shadowmesh_t *mesh = Mod_ShadowMesh_Begin(mod_mempool, triangles * 3, room);
	for (i = 0;i < COUNT(vertices);i++) vertices[i] = component();
	for (i = 0;i < COUNT(elements);i++) elements[i] = rnd(64);
	for (i = 0;i < triangles;i += k)
	{
		k = 1 + rnd(triangles - i);
		Mod_ShadowMesh_AddMesh(mesh, vertices, k, elements + i * 3);
		if (rnd(9) == 0) Mod_ShadowMesh_AddMesh(mesh, vertices, 0, elements);
	}
	if (mesh->numtriangles == room) counts[N_FULL]++;
	if (mesh->numverts < mesh->numtriangles * 3) counts[N_WELDED]++;
	if (mesh->numverts < mesh->maxverts) put(TAG("addv", 0), Mod_ShadowMesh_AddVertex(mesh, vertices + 3 * rnd(64)));
	i = rnd(16);
	Mod_ShadowMesh_CalcBBox(mesh, i & 1 ? mins : NULL, i & 2 ? maxs : NULL, i & 4 ? center : NULL, i & 8 ? &radius : NULL);
	for (k = 0;k < 3;k++) { if (i & 1) put(TAG("mins", k), fbits(mins[k])); if (i & 2) put(TAG("maxs", k), fbits(maxs[k])); if (i & 4) put(TAG("cent", k), fbits(center[k])); }
	if (i & 8) put(TAG("radi", 0), fbits(radius));
	mesh = Mod_ShadowMesh_Finish(mesh, CHANCE(50));
	put(TAG("mesh", 0), hash(mesh->element3i, mesh->numtriangles * 12)); put(TAG("mesh", 1), hash(mesh->vertex3f, mesh->numverts * 12));
	if (CHANCE(70)) Mod_ShadowMesh_Free(mesh);
}

/// some vertices with their places in the hash table, as Mod_Mesh_IndexForVertex adds them
static void addvertices(model_t *m, int n)
{
	surfmesh_t *mesh = &m->surfmesh;
	int i;
	if (!mesh->data_vertexhash)
	{
		mesh->num_vertexhashsize = 4096;
		mesh->data_vertexhash = (int *)Mem_Alloc(m->mempool, 4096 * 4); memset(mesh->data_vertexhash, -1, 4096 * 4);
		mesh->data_vertexhashslot = (int *)Mem_Alloc(m->mempool, 1024 * 4);
	}
	for (i = 0;i < n && mesh->num_vertices < 1024;i++)
	{
		int slot = rnd(4096);
		if (mesh->data_vertexhash[slot] >= 0) slot = -1;
		else mesh->data_vertexhash[slot] = mesh->num_vertices;
		mesh->data_vertexhashslot[mesh->num_vertices++] = slot;
	}
	mesh->num_triangles += n;
}
static int drawflags(void) { return rnd(6) | (rnd(4) == 0 ? 0x1000 : 0); }
static void dynamicmesh(void)
{
	static const char *const names[] = {"gfx/a", "gfx/b", "gfx/conchars", "gfx/b2", "", "gfx/colors/col1", "gfx/hud/luma/health"};
	int i, n, before = texturesloaded;
	if (!meshmodel) { meshmodel = (model_t *)test_alloc(sizeof(model_t)); Mod_Mesh_Create(meshmodel, CHANCE(50) ? "@ui" : "@polygons"); if (CHANCE(30)) { meshmodel->max_textures = 1 + rnd(5); meshmodel->data_textures = (texture_t *)Mem_Alloc(meshmodel->mempool, meshmodel->max_textures * sizeof(texture_t)); } else if (CHANCE(10)) { meshmodel->max_textures = 600; meshmodel->num_textures = 598; meshmodel->data_textures = (texture_t *)Mem_Alloc(meshmodel->mempool, 600 * sizeof(texture_t)); } }
	Mod_Mesh_Reset(meshmodel);
	for (i = 0, n = rnd(CHANCE(10) ? 300 : 20);i < n;i++)
	{
		char name[32];
		texture_t *t;
		msurface_t *s;
		const char *k = names[rnd(COUNT(names))];
		if (rnd(30) == 0) { snprintf(name, sizeof(name), "pic%d", rnd(300)); k = name; }
		t = Mod_Mesh_GetTexture(meshmodel, k, drawflags(), rnd(3), rnd(20) ? 1 : 2);
		put(TAG("getx", 0), ptr(t)); put(TAG("getx", 1), t->customblendfunc[0] << 16 | t->customblendfunc[1]); put(TAG("getx", 2), t->basematerialflags); put(TAG("getx", 3), t->currentmaterialflags);
		s = Mod_Mesh_AddSurface(meshmodel, t, CHANCE(60));
		if (s->num_vertices) counts[N_BATCHED]++;
		put(TAG("surf", 0), ptr(s));
		s->num_vertices += 3; s->num_triangles++;
		addvertices(meshmodel, rnd(6));
	}
	if (texturesloaded != before) counts[N_TEXTURES]++;
	if (rnd(20) == 0) { Mod_Mesh_Destroy(meshmodel); meshmodel = NULL; }
}
static void custommaterial(void)
{
	texture_t *t = (texture_t *)test_alloc(sizeof(*t));
	if (CHANCE(50)) dp_strlcpy(t->name, "before", sizeof(t->name));
	Mod_LoadCustomMaterial(mod_mempool, t, anyname(), rnd(50), rnd(3) ? MATERIALFLAG_WALL : rnd(2) ? MATERIALFLAG_SKY : MATERIALFLAG_NODRAW, CHANCE(80) ? anyskinframe() : NULL);
	if (CHANCE(50)) t->shaderpasses[1 + rnd(3)] = Mod_CreateShaderPass(mod_mempool, anyskinframe());
	if (CHANCE(60)) Mod_UnloadCustomMaterial(t, CHANCE(50));
}
static void decompile(void)
{
	cmd_state_t *cmd = (cmd_state_t *)calloc(1, sizeof(*cmd));
	cmd->argc = CHANCE(95) ? 2 : 1; cmd->argv[0] = "modeldecompile"; cmd->argv[1] = CHANCE(15) ? "*1" : anyname(); cmd->null_string = "";
	Mod_Decompile_f(cmd);
	free(cmd);
}

/// function and text pointers are different on both sides
static void same_pointers(void)
{
	void *const functions[] = {(void *)R_Mod_DrawSky, (void *)R_Mod_DrawAddWaterPlanes, (void *)R_Model_Null_Draw, (void *)R_Mod_Draw, (void *)R_Mod_DrawDepth, (void *)R_Mod_DrawDebug, (void *)R_Mod_DrawPrepass, (void *)R_Mod_GetLightInfo, (void *)R_Mod_DrawShadowMap, (void *)R_Mod_DrawLight};
	size_t i, k;
	for (i = 0;i < arena_used / sizeof(void *);i++)
	{
		void **p = (void **)arena + i;
		if (*p) for (k = 0;k < COUNT(functions);k++) if (*p == functions[k]) *p = (void *)(k + 1);
	}
	for (i = 0;i <= Mem_ExpandableArray_IndexRange(&models);i++)
	{
		model_t *m = (model_t *)Mem_ExpandableArray_RecordAtIndex(&models, i);
		if (m && m->modeldatatypestring) m->modeldatatypestring = (const char *)(size_t)text(m->modeldatatypestring);
	}
}

static void reset(uint64_t seed, unsigned char *memory, size_t size)
{
	memset(counts, 0, sizeof(counts));
	arena = memory; arena_max = size; arena_used = 0; log_used = 0; blocks = NULL; meshmodel = NULL; loadmodel = NULL; q3shaders_mem = NULL;
	version = 0; cut = 0; nofiles = false; vid_opened = rnd(2); texturesloaded = 0;
	rng2 = seed * 12345 | 1; rnd2(1);
	memset(&cl, 0, sizeof(cl)); memset(&cls, 0, sizeof(cls));
	dp_strlcpy(cl.model_name[1], "maps/a.bsp", sizeof(cl.model_name[1]));
	tempmempool = Mem_AllocPool("temp", 0, NULL);
	mod_mempool = Mem_AllocPool("models", 0, NULL);
	Mem_ExpandableArray_NewArray(&models, mod_mempool, sizeof(model_t), 16);
}

void TEST_NAME(run)(uint64_t seed, unsigned char *memory, size_t size, uint64_t *log, size_t logsize, test_result_t *result)
{
	int i, n, k;
	model_t *m;
	fast = false;
	test_log = log; log_max = logsize;
	rng = seed * 77 | 1; rnd(1);
	reset(seed, memory, size);
	cls.state = CHANCE(10) ? ca_dedicated : ca_disconnected;
	set(&cl_stainmaps_clearonload, CHANCE(70)); set(&developer_loading, CHANCE(50)); set(&developer_extra, CHANCE(50)); set(&gl_paranoid, CHANCE(30)); set(&mod_noshader_default_offsetmapping, CHANCE(50) * 0.5f);
	for (i = 0, n = 5 + rnd(30);i < n;i++)
	{
		int what = rnd(18);
		put(TAG("STEP", what), i);
		switch (what)
		{
		default: k = rnd(8); m = Mod_ForName(k ? anyname() : "*1", CHANCE(50), CHANCE(40), k ? rnd(9) ? NULL : "" : "maps/a.bsp"); put(TAG("mode", 0), ptr(m)); put(TAG("mode", 1), m->loaded); if (m->wanttangents) counts[N_TANGENTS]++; break;
		case 0: Mod_ClearUsed(); break;
		case 1: k = (int)models.numarrays; if (CHANCE(50)) Mod_ClearUsed(); if (CHANCE(50)) Mod_ForName(anyname(), false, false, NULL); Mod_PurgeUnused(); counts[N_PURGED]++; break;
		case 2: mod_start(); break;
		case 3: if (CHANCE(20)) { mod_shutdown(); counts[N_UNLOAD]++; } break;
		case 4: mod_newmap(); break;
		case 5: version++; counts[N_CHANGED]++; nofiles = CHANCE(5); Mod_Reload(); break;
		case 6: Mod_Print_f(NULL); break;
		case 7: shadowmesh(); break;
		case 8: any(NULL, true); if (anyloaded) { Mod_CreateCollisionMesh(anyloaded); counts[N_COLLISION]++; } break;
		case 9: any(NULL, true); if (anyloaded) { loadmodel = anyloaded; Mod_MakeSortedSurfaces(anyloaded); Mod_SetDrawSkyAndWater(anyloaded); if (gl_paranoid.integer && anyloaded->surfmesh.data_element3s && cls.state != ca_dedicated) { anyloaded->surfmesh.data_element3s[0]++; counts[N_PARANOID]++; } Mod_BuildVBOs(); } break;
		case 10: { float v[30]; for (k = 0;k < 30;k++) v[k] = component() * 1.37f; Mod_SnapVertices(rnd(2) + 2, rnd(11), v, rnd(3) ? 0.03125f : rnd(2) ? 0.1f : 0); for (k = 0;k < 30;k++) put(TAG("snap", k), fbits(v[k])); break; }
		case 11: case 12: dynamicmesh(); break;
		case 13: custommaterial(); break;
		case 14: decompile(); break;
		}
		if (any(NULL, false), anyloaded) counts[N_FOUND]++;
	}
	same_pointers();
	counts[N_LONG] = cut;
	result->words = log_used; result->used = arena_used; memcpy(result->counts, counts, sizeof(counts));
}

/// `what`: see tests/models_diff.rs
void TEST_NAME(bench)(int what, int loops, unsigned char *memory, size_t size)
{
	static qbool prepared;
	static size_t used;
	static float *vertices;
	static int *elements;
	static model_t ui, *map;
	static char names[600][40];
	int i, n;
	fast = true;
	if (!prepared)
	{
		rng = 99; reset(1, memory, size);
		for (i = 0;i < 600;i++)
		{
			model_t *m;
			snprintf(names[i], 40, i < 300 ? "models/weapons/g_%d.md3" : "*%d", i);
			m = Mod_FindName(names[i], i < 300 ? NULL : names[0]);
			m->loaded = true;
		}
		vertices = (float *)test_alloc(60000 * 12); elements = (int *)test_alloc(60000 * 12);
		for (i = 0;i < 60000 * 3;i++) { vertices[i] = rnd(40) * 16; elements[i] = rnd(3000); }
		map = (model_t *)test_alloc(sizeof(*map));
		map->mempool = mod_mempool; map->num_surfaces = 20000; map->num_textures = 200;
		map->data_textures = (texture_t *)test_alloc(200 * sizeof(texture_t));
		map->data_surfaces = (msurface_t *)test_alloc(20000 * sizeof(msurface_t));
		map->brush.numsubmodels = 1; map->brush.submodels = (model_t **)test_alloc(8); map->brush.submodels[0] = map; map->submodelsurfaces_end = 20000;
		map->modelsurfaces_sorted = (int *)test_alloc(80000);
		for (i = 0;i < 20000;i++) { map->data_surfaces[i].texture = map->data_textures + rnd(200); map->data_surfaces[i].lightmaptexture = (rtexture_t *)(size_t)(rnd(20) * 64); }
		Mod_Mesh_Create(&ui, "@ui");
		for (i = 0;i < 150;i++) Mod_Mesh_GetTexture(&ui, va(names[599], 40, "gfx/hud/luma/icon%d", i), 0, 1, 1);
		snprintf(names[599], 40, "*599");
		prepared = true; used = arena_used;
	}
	loadmodel = map;
	for (n = 0;n < loops;n++)
	{
		arena_used = used; blocks = NULL;
		switch (what)
		{
		case 0: for (i = 0;i < 600;i++) Mod_FindName(names[i], i < 300 ? NULL : names[0]); break;
		case 1: { shadowmesh_t *mesh = Mod_ShadowMesh_Alloc(mod_mempool, 60000, 20000); Mod_ShadowMesh_AddMesh(mesh, vertices, 20000, elements); memset(mesh->vertexhashtable, 0, SHADOWMESHVERTEXHASH * sizeof(void *)); break; }
		case 2: { float mins[3], maxs[3], center[3], radius; shadowmesh_t mesh; mesh.vertex3f = vertices; mesh.numverts = 60000; Mod_ShadowMesh_CalcBBox(&mesh, mins, maxs, center, &radius); break; }
		case 3: Mod_MakeSortedSurfaces(map); break;
		case 4: Mod_SetDrawSkyAndWater(map); break;
		case 5: Mod_Mesh_Reset(&ui); for (i = 0;i < 1000;i++) Mod_Mesh_AddSurface(&ui, Mod_Mesh_GetTexture(&ui, ui.data_textures[i * 7 % 150].name, 0, 1, 1), true); break;
		case 6: Mod_SnapVertices(3, 60000, vertices, 0.03125f); break;
		}
	}
}
