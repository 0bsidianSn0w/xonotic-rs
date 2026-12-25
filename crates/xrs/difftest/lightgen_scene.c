// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// A small room with lights for the lightmap generator of model_shared.c, see difftest/lightgen.rs. The common part of
// models_scene.c (random numbers, log, memory) comes before it. The memory of both sides has a different layout, so
// what the generator allocates is outside of the arena and its contents go to the log at the end.

enum { L_LIGHTS, L_TREES, L_NOTREE, L_LIT, L_SHADOW, L_TEXTURES, L_LARGER, L_MANY, L_TRACES, L_GRID, L_COLORS, L_POINTS, L_NOLIGHTS, L_SUBMODELS, L_FREED, L_DEGRADED };

mempool_t *tempmempool;
client_state_t cl;
viddef_t vid;
model_t *loadmodel;
cvar_t mod_q3bsp_nolightmaps, r_shadow_lightattenuationdividebias, r_shadow_lightattenuationlinearscale, mod_generatelightmaps_unitspersample, mod_generatelightmaps_borderpixels, mod_generatelightmaps_texturesize,
	mod_generatelightmaps_lightmapsamples, mod_generatelightmaps_vertexsamples, mod_generatelightmaps_gridsamples, mod_generatelightmaps_lightmapradius, mod_generatelightmaps_vertexradius, mod_generatelightmaps_gridradius;
static void set(cvar_t *c, float value) { c->value = value; c->integer = (int)value; }

static struct { qbool there; float origin[3], radius, color[3]; } lights[16];
static int numlights;
int R_Shadow_GetRTLightInfo(unsigned int index, float *origin, float *radius, float *color)
{
	if (index >= (unsigned)numlights) return -1;
	if (!lights[index].there) return 0;
	VectorCopy(lights[index].origin, origin); *radius = lights[index].radius; VectorCopy(lights[index].color, color);
	return 1;
}

static int neednodes; // trees with fewer nodes are too small
void SVBSP_Init(svbsp_t *b, const float *origin, int maxnodes, svbsp_node_t *nodes) { put(TAG("tree", 0), maxnodes); Original_Init(b, origin, maxnodes, nodes); if (maxnodes >= neednodes) counts[L_TREES]++; if (maxnodes == 1 << 22) counts[L_NOTREE]++; }
static uint64_t calls;
int SVBSP_AddPolygon(svbsp_t *b, int numpoints, const float *points, int insertoccluder, void (*callback)(void *pointer1, int number1, svbsp_t *b, int numpoints, const float *points), void *pointer1, int number1)
{
	int r = Original_AddPolygon(b, numpoints, points, insertoccluder, callback, pointer1, number1);
	if (!fast) calls = calls * 31 + hash(points, numpoints * 12);
	if (b->maxnodes < neednodes) b->ranoutofnodes = 1;
	return r;
}

void Mod_AllocLightmap_Init(mod_alloclightmap_state_t *state, mempool_t *mempool, int width, int height)
{
	int y;
	put(TAG("rows", 0), width);
	if (width > 64) counts[L_LARGER]++;
	state->width = width; state->height = height; state->currentY = 0;
	state->rows = (mod_alloclightmap_row_t *)Mem_Alloc(mempool, height * sizeof(*state->rows));
	for (y = 0;y < height;y++) state->rows[y].rowY = -1;
}
void Mod_AllocLightmap_Reset(mod_alloclightmap_state_t *state) { int y; put(TAG("rows", 1), 0); counts[L_DEGRADED]++; state->currentY = 0; for (y = 0;y < state->height;y++) { state->rows[y].currentX = 0; state->rows[y].rowY = -1; } }
void Mod_AllocLightmap_Free(mod_alloclightmap_state_t *state) { put(TAG("rows", 2), 0); Mem_Free(state->rows); memset(state, 0, sizeof(*state)); }
/// the original without a look at rows that don't exist
qbool Mod_AllocLightmap_Block(mod_alloclightmap_state_t *state, int width, int height, int *outx, int *outy)
{
	mod_alloclightmap_row_t *row;
	put(TAG("bloc", 0), (uint64_t)(uint32_t)width << 32 | (uint32_t)height);
	if (width < 0 || height < 0 || width > state->width || height >= state->height) return false;
	row = state->rows + height;
	if (row->rowY < 0 || row->currentX + width > state->width)
	{
		if (state->currentY + height > state->height) return false;
		row->rowY = state->currentY; row->currentX = 0; state->currentY += height;
	}
	*outy = row->rowY; *outx = row->currentX; row->currentX += width;
	return true;
}

rtexturepool_t *R_AllocTexturePool(void) { put(TAG("tpoo", 0), 0); return (rtexturepool_t *)8; }
static size_t numtextures;
rtexture_t *R_LoadTexture2D(rtexturepool_t *pool, const char *name, int width, int height, const unsigned char *data, textype_t textype, int flags, int miplevel, const unsigned int *palette)
{
	put(TAG("text", 0), text(name)); put(TAG("text", 1), hash(data, width * height * 4)); put(TAG("text", 2), width); put(TAG("text", 3), height); put(TAG("text", 4), textype); put(TAG("text", 5), flags); put(TAG("text", 6), miplevel); put(TAG("text", 7), ptr(pool)); put(TAG("text", 8), ptr(palette));
	counts[L_TEXTURES]++;
	return (rtexture_t *)(1000 + ++numtextures);
}
void R_FreeTexture(rtexture_t *rt) { put(TAG("frtx", 0), ptr(rt)); counts[L_FREED]++; }
void R_Mesh_DestroyMeshBuffer(r_meshbuffer_t *b) { put(TAG("dbuf", 0), ptr(b)); }
static uint64_t traces;
static void traceline(model_t *model, const struct frameblend_s *frameblend, const struct skeleton_s *skeleton, trace_t *trace, const vec3_t start, const vec3_t end, int hitsupercontents, int skipsupercontents, int skipmaterialflags)
{
	memset(trace, 0, sizeof(*trace));
	// a pillar in the middle
	trace->fraction = fabs(end[0] + end[1]) < 30 ? fabs(start[2]) * 0.01f : 1;
	if (trace->fraction > 1) trace->fraction = 1;
	if (fast) return;
	traces = (traces * 31 + hash(start, 12)) * 31 + hash(end, 12) + hitsupercontents + skipsupercontents * 3 + skipmaterialflags * 7 + (model == cl.worldmodel) * 5;
	counts[L_TRACES]++;
}

// THE SLICES
static model_t *room;
static void makeroom(int surfaces, int size, qbool odd)
{
	int i, k, n, vertices;
	surfmesh_t *mesh;
	room = (model_t *)test_alloc(sizeof(*room));
	room->mempool = tempmempool; room->num_surfaces = surfaces; room->submodelsurfaces_end = surfaces;
	room->TraceLine = odd && CHANCE(10) ? NULL : traceline;
	room->data_textures = (texture_t *)test_alloc(3 * sizeof(texture_t));
	room->data_textures[1].basematerialflags = MATERIALFLAG_NOSHADOW;
	room->data_surfaces = (msurface_t *)test_alloc(surfaces * sizeof(msurface_t));
	for (i = 0, n = 0;i < surfaces;i++)
	{
		msurface_t *s = room->data_surfaces + i;
		s->texture = room->data_textures + rnd(3);
		s->num_firsttriangle = n; s->num_triangles = odd && CHANCE(10) ? 0 : 1 + rnd(4);
		s->lightmaptexture = (rtexture_t *)3; s->lightmapinfo = (msurface_lightmapinfo_t *)64;
		n += s->num_triangles;
	}
	vertices = 3 + n * 2;
	mesh = &room->surfmesh;
	mesh->num_vertices = vertices; mesh->num_triangles = n;
	mesh->data_vertex3f = (float *)test_alloc(vertices * 12); mesh->data_normal3f = (float *)test_alloc(vertices * 12); mesh->data_svector3f = (float *)test_alloc(vertices * 12); mesh->data_tvector3f = (float *)test_alloc(vertices * 12);
	mesh->data_texcoordtexture2f = (float *)test_alloc(vertices * 8);
	if (CHANCE(50)) mesh->data_texcoordlightmap2f = (float *)test_alloc(vertices * 8);
	if (CHANCE(50)) mesh->data_lightmapcolor4f = (float *)test_alloc(vertices * 16);
	for (i = 0;i < vertices * 3;i++) { mesh->data_vertex3f[i] = (int)rnd(size * 2) - size; mesh->data_normal3f[i] = (int)rnd(3) - 1; mesh->data_svector3f[i] = i; mesh->data_tvector3f[i] = -i; }
	for (i = 0;i < vertices * 2;i++) { mesh->data_texcoordtexture2f[i] = i; if (mesh->data_texcoordlightmap2f) mesh->data_texcoordlightmap2f[i] = i * 2; }
	for (i = 0;i < vertices * 4 && mesh->data_lightmapcolor4f;i++) mesh->data_lightmapcolor4f[i] = i * 0.5f;
	mesh->data_element3i = (int *)test_alloc((n + 1) * 12);
	if (CHANCE(80)) mesh->data_element3s = (unsigned short *)test_alloc((n + 1) * 6);
	for (i = 0;i < n * 3;i++) mesh->data_element3i[i] = rnd(vertices);
	for (i = 0;i < surfaces;i++)
	{
		msurface_t *s = room->data_surfaces + i;
		VectorSet(s->mins, 1e9f, 1e9f, 1e9f); VectorSet(s->maxs, -1e9f, -1e9f, -1e9f);
		for (k = 0;k < s->num_triangles * 3;k++) { const float *v = mesh->data_vertex3f + 3 * mesh->data_element3i[s->num_firsttriangle * 3 + k]; int j; for (j = 0;j < 3;j++) { s->mins[j] = min(s->mins[j], v[j]); s->maxs[j] = max(s->maxs[j], v[j]); } }
	}
	if (odd && CHANCE(50)) { mesh->data_vertex3f_vertexbuffer = (r_meshbuffer_t *)test_alloc(sizeof(r_meshbuffer_t)); mesh->data_vertex3f_vertexbuffer->isdynamic = rnd(2); }
	if (odd && CHANCE(50)) mesh->data_element3s_indexbuffer = (r_meshbuffer_t *)test_alloc(sizeof(r_meshbuffer_t));
	if (CHANCE(30))
	{
		n = room->brush.numsubmodels = 1 + rnd(3);
		room->brush.submodels = (model_t **)test_alloc(n * sizeof(model_t *));
		for (i = 0;i < n;i++) { room->brush.submodels[i] = i ? (model_t *)test_alloc(sizeof(model_t)) : room; room->brush.submodels[i]->brushq1.num_lightstyles = 3; }
		counts[L_SUBMODELS]++;
	}
	if (odd && CHANCE(20))
	{
		room->brushq3.num_mergedlightmaps = 2;
		room->brushq3.data_lightmaps = (rtexture_t **)Mem_Alloc(tempmempool, 16); room->brushq3.data_lightmaps[rnd(2)] = (rtexture_t *)5;
		room->brushq3.data_deluxemaps = (rtexture_t **)Mem_Alloc(tempmempool, 16); room->brushq3.data_deluxemaps[rnd(2)] = (rtexture_t *)6;
	}
	for (i = 0;i < 3;i++) { room->brushq3.num_lightgrid_isize[i] = odd ? rnd(5) : 12; room->brushq3.num_lightgrid_imins[i] = -2; room->brushq3.num_lightgrid_cellsize[i] = 8 << rnd(4); }
	n = room->brushq3.num_lightgrid_isize[0] * room->brushq3.num_lightgrid_isize[1] * room->brushq3.num_lightgrid_isize[2];
	room->brushq3.data_lightgrid = (q3dlightgrid_t *)test_alloc((n + 1) * sizeof(q3dlightgrid_t));
	numlights = odd ? rnd(6) : 8;
	for (i = 0;i < numlights;i++)
	{
		lights[i].there = !odd || rnd(5);
		for (k = 0;k < 3;k++) { lights[i].origin[k] = (int)rnd(size * 2) - size; lights[i].color[k] = rnd(20) * 0.1f; }
		lights[i].radius = 20 + rnd(size * 4);
		counts[L_LIGHTS]++;
	}
	if (!numlights) counts[L_NOLIGHTS]++;
}
static void reset(uint64_t seed, unsigned char *memory, size_t size)
{
	memset(counts, 0, sizeof(counts));
	arena = memory; arena_max = size; arena_used = 0; log_used = 0; outside = true; alive = 0; calls = traces = 0; numtextures = 0;
	rng = seed * 77 | 1; rnd(1);
	srand((unsigned)seed);
	tempmempool = (mempool_t *)test_alloc(sizeof(mempool_t));
	set(&r_shadow_lightattenuationdividebias, 1); set(&r_shadow_lightattenuationlinearscale, 2);
}

void TEST_NAME(run)(uint64_t seed, unsigned char *memory, size_t size, uint64_t *log, size_t logsize, test_result_t *result)
{
	int i, k, n;
	surfmesh_t *mesh;
	fast = false;
	test_log = log; log_max = logsize;
	reset(seed, memory, size);
	neednodes = CHANCE(80) ? 0 : CHANCE(95) ? 1 << 15 : 1 << 30;
	i = 1 + rnd(20);
	makeroom(i, CHANCE(80) ? 40 : 200, true);
	cl.worldmodel = CHANCE(95) ? room : NULL;
	vid.maxtexturesize_2d = 64 << rnd(3);
	set(&mod_q3bsp_nolightmaps, CHANCE(15)); set(&mod_generatelightmaps_unitspersample, CHANCE(5) ? 0 : 1 << (2 + rnd(4)));
	if (!mod_generatelightmaps_unitspersample.value) vid.maxtexturesize_2d = 64;
	set(&mod_generatelightmaps_borderpixels, rnd(4)); set(&mod_generatelightmaps_texturesize, 64 << rnd(4));
	set(&mod_generatelightmaps_lightmapsamples, rnd(9)); set(&mod_generatelightmaps_vertexsamples, rnd(CHANCE(10) ? 100 : 9)); set(&mod_generatelightmaps_gridsamples, rnd(20));
	set(&mod_generatelightmaps_lightmapradius, rnd(20)); set(&mod_generatelightmaps_vertexradius, rnd(20)); set(&mod_generatelightmaps_gridradius, rnd(70));
	loadmodel = (model_t *)5;
	Mod_GenerateLightmaps(room);
	put(TAG("aliv", 0), alive); put(TAG("load", 0), ptr(loadmodel)); put(TAG("call", 0), calls); put(TAG("trac", 0), traces);
	// what is in the new memory
	mesh = &room->surfmesh;
	n = mesh->num_vertices;
	#define LOGF(name, field, count) if (mesh->field) for (i = 0;i < n * (count);i++) put(TAG(name, i), fbits(mesh->field[i]));
	LOGF("vert", data_vertex3f, 3) LOGF("norm", data_normal3f, 3) LOGF("svec", data_svector3f, 3) LOGF("tvec", data_tvector3f, 3) LOGF("texc", data_texcoordtexture2f, 2) LOGF("lmtc", data_texcoordlightmap2f, 2) LOGF("colo", data_lightmapcolor4f, 4)
	for (i = 0;i < n;i++) counts[mesh->data_lightmapcolor4f[i * 4] > 0 ? L_LIT : L_SHADOW]++;
	for (i = 0;i < room->brushq3.num_mergedlightmaps && room->brushq3.data_lightmaps;i++) { put(TAG("ligh", i), ptr(room->brushq3.data_lightmaps[i])); put(TAG("delu", i), ptr(room->brushq3.data_deluxemaps[i])); }
	if (room->brushq3.num_mergedlightmaps > 1 && room->brushq3.data_lightmaps) counts[L_MANY]++;
	counts[L_GRID] += room->brushq3.num_lightgrid_isize[0] * room->brushq3.num_lightgrid_isize[1] * room->brushq3.num_lightgrid_isize[2];
	put(TAG("poin", 0), room->brush.LightPoint == Mod_GenerateLightmaps_LightPoint);
	for (i = 0;i < 10;i++)
	{
		float pos[3], ambient[3], diffuse[3], dir[3];
		VectorSet(pos, (int)rnd(80) - 40, (int)rnd(80) - 40, (int)rnd(80) - 40);
		Mod_GenerateLightmaps_LightPoint(CHANCE(90) ? room : NULL, pos, ambient, diffuse, dir);
		for (k = 0;k < 3;k++) { put(TAG("ambi", k), fbits(ambient[k])); put(TAG("diff", k), fbits(diffuse[k])); put(TAG("ldir", k), fbits(dir[k])); }
		if (diffuse[0] > 0) counts[L_POINTS]++;
	}
	put(TAG("trac", 1), traces);
	// pointers into it are different on both sides
	free((block_t *)mesh->data_vertex3f - (n ? 1 : 0));
	if (room->brushq3.data_lightmaps) { free((block_t *)room->brushq3.data_lightmaps - 1); free((block_t *)room->brushq3.data_deluxemaps - 1); }
	room->brushq3.data_lightmaps = room->brushq3.data_deluxemaps = NULL;
	mesh->data_vertex3f = mesh->data_normal3f = mesh->data_svector3f = mesh->data_tvector3f = mesh->data_texcoordtexture2f = mesh->data_texcoordlightmap2f = mesh->data_lightmapcolor4f = NULL;
	for (i = 0;i < room->brush.numsubmodels;i++) { put(TAG("subm", i), room->brush.submodels[i]->surfmesh.num_vertices); room->brush.submodels[i]->surfmesh = *mesh; }
	room->brush.LightPoint = NULL; room->TraceLine = NULL;
	outside = false;
	result->words = log_used; result->used = arena_used; memcpy(result->counts, counts, sizeof(counts));
}

/// the whole generator
void TEST_NAME(bench)(int what, int loops, unsigned char *memory, size_t size)
{
	fast = true;
	memset(memory, 0, 4 << 20);
	reset(3, memory, size);
	neednodes = 0;
	makeroom(60, 100, false);
	cl.worldmodel = room; vid.maxtexturesize_2d = 1024;
	set(&mod_q3bsp_nolightmaps, 0); set(&mod_generatelightmaps_unitspersample, 4); set(&mod_generatelightmaps_borderpixels, 2); set(&mod_generatelightmaps_texturesize, 1024);
	set(&mod_generatelightmaps_lightmapsamples, 16); set(&mod_generatelightmaps_vertexsamples, 16); set(&mod_generatelightmaps_gridsamples, 64);
	set(&mod_generatelightmaps_lightmapradius, 16); set(&mod_generatelightmaps_vertexradius, 16); set(&mod_generatelightmaps_gridradius, 64);
	if (what) set(&mod_q3bsp_nolightmaps, 1);
	else room->brushq3.num_lightgrid_isize[0] = 0;
	Mod_GenerateLightmaps(room);
	free((block_t *)room->surfmesh.data_vertex3f - 1);
	if (room->brushq3.data_lightmaps) { free((block_t *)room->brushq3.data_lightmaps - 1); free((block_t *)room->brushq3.data_deluxemaps - 1); }
}
