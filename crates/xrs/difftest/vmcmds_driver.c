// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
// The driver of tests/vmcmds_diff.rs (see vmcmds.rs): state for both sides, random parameters for each builtin, and the
// comparison.

enum { MAXED = 1100, FIELDS = sizeof(((prvm_prog_t *)0)->fieldoffsets) / 4, GLOBALS = sizeof(((prvm_prog_t *)0)->globaloffsets) / 4, NF = 3 * FIELDS + 8, NG = 128 + 3 * GLOBALS, SKELS = 4, MODELS = 10, VERTS = 40, KNOWN = 40, TEMP = 1 << 21, BUFFERS = 6, NFILES = 7, CVARS = 40,
	BUILTINS = sizeof(vmc_names) / sizeof(*vmc_names) };

static float vmc_fields[2][MAXED * NF], vmc_globals[2][NG];
static prvm_edict_t vmc_edicts[2][MAXED]; static struct edict_engineprivate_s vmc_priv[2][MAXED];
static mfunction_t vmc_function[2];
static model_t vmc_models[MODELS]; static animscene_t vmc_scenes[8]; static aliasbone_t vmc_bones[16]; static aliastag_t vmc_tags[60 * 3]; static short vmc_poses[60 * 16 * 7];
static msurface_t vmc_surfaces[6]; static texture_t vmc_textures[2]; static int vmc_elements[64 * 3]; static float vmc_verts[7][MODELS][VERTS * 4];
static struct { skeleton_t s; matrix4x4_t m[16]; } vmc_skels[2][SKELS];
static char vmc_const[4000], vmc_tempdata[2][TEMP]; static const char *vmc_known[2][KNOWN]; static unsigned char vmc_knownflags[2][KNOWN]; static char vmc_long[17000];
static int vmc_stringofs[64], vmc_numstrings;
static memexpandablearray_array_t vmc_arrays[2][2]; static prvm_stringbuffer_t vmc_buffers[2][2][64]; static unsigned char vmc_flags[2][2][64];
static cvar_t vmc_cvarlist[CVARS]; static char vmc_cvarnames[CVARS][40];
static char *vmc_filedata[NFILES]; static int vmc_filesize[NFILES], vmc_filefd[NFILES];
static int vmc_stats[2][MAX_CL_STATS + 4];
static unsigned long long vmc_rng[2]; static int vmc_maxed, vmc_which; static char vmc_failure[4000];

static unsigned rnd(void) { unsigned long long x = vmc_rng[vmc_side]; x ^= x << 13; x ^= x >> 7; x ^= x << 17; vmc_rng[vmc_side] = x; return (unsigned)(x >> 24); }
static int below(int n) { return (int)(rnd() % (unsigned)n); }
static float rf(void)
{
	switch (below(24))
	{
	case 0: case 1: return 0; case 2: return -0.0f; case 3: return 1; case 4: return -1; case 5: return (float)below(400) - 200; case 6: return (rnd() & 1 ? 1e10f : -3e9f) * (1 + below(5)); case 7: return below(5) ? 0.5f : 1.0f / 0.0f;
	case 8: return below(6) ? 1e-3f : 0.0f / 0.0f; default: return ((int)(rnd() % 200001) - 100000) * 0.0037f;
	}
}
static float tame(void) { return below(4) ? ((int)(rnd() % 20001) - 10000) * 0.037f : 0; }
static float unit(void) { return ((int)(rnd() % 2001) - 1000) * 0.001f; }
static void vmc_floats(const char *what, const float *f, int n) { int i; vmc_print("%s", what); for (i = 0;i < n;i++) vmc_print(" %08x", f[i] != f[i] ? 0x7fc00000 : *(int *)&f[i]); vmc_print("\n"); }

#define PROG (&vmc_progs[vmc_side][vmc_which])
#define FLD(ed, name) (vmc_fields[vmc_side][(ed) * NF + prog->fieldoffsets.name])
#define FLI(ed, name) (*(int *)&FLD(ed, name))
#define GLB(name) (vmc_globals[vmc_side][prog->globaloffsets.name])
static float modelindex(void) { return below(12) ? below(12) - 1 + (below(8) ? 0 : 0.4f) : rf(); }

// ---- files ----
static qfile_t *readable(int i)
{
	char path[64]; qfile_t *f;
	if (i & 1) f = C_FS_FileFromData((unsigned char *)vmc_filedata[i], vmc_filesize[i], true);
	else { snprintf(path, sizeof(path), "/proc/self/fd/%i", vmc_filefd[i]); f = C_FS_SysOpen(path, "rb", false); }
	if (!f) abort();
	vmc_open[vmc_side]++; return f;
}
/// data/0 to data/6; 3 to 6 without "data/" too
static qfile_t *vmc_openfile(const char *name, qbool quiet)
{
	int data = !strncmp(name, "data/", 5); const char *n = data ? name + 5 : name;
	vmc_print("open \"%.100s\" %i\n", name, quiet);
	if (n[0] < '0' || n[0] >= '0' + NFILES || n[1] || (data && n[0] >= '3')) return NULL;
	return readable(n[0] - '0');
}
static void makefiles(void)
{
	int i, k, n, len; static const int lines[NFILES] = {0, 12, 200, 9, 3, 1, 60};
	// both sides have the same files
	static unsigned long long after; if (vmc_side) { vmc_rng[1] = after; return; }
	for (i = 0;i < NFILES;i++)
	{
		char *p; if (vmc_filedata[i]) { free(vmc_filedata[i]); close(vmc_filefd[i]); }
		p = vmc_filedata[i] = malloc((size_t)(lines[i] + 1) * 80 + 70000);
		for (k = 0;k < lines[i];k++)
		{
			for (n = 0, len = i == 4 ? VM_TEMPSTRING_MAXSIZE - 3 + below(6) : below(5) ? below(40) : below(3) ? 0 : 60;n < len;n++) *p++ = below(60) ? 'a' + (n + k) % 26 : below(3) ? 0x80 + below(128) : 0;
			switch (below(6)) { case 0: *p++ = '\r'; break; case 1: *p++ = '\r'; *p++ = '\n'; break; default: *p++ = '\n'; }
		}
		if (i == 5 || !below(4)) p--;
		if (p < vmc_filedata[i]) p = vmc_filedata[i];
		vmc_filesize[i] = p - vmc_filedata[i];
		vmc_filefd[i] = syscall(SYS_memfd_create, "vmcmds", 0);
		if (vmc_filefd[i] < 0 || write(vmc_filefd[i], vmc_filedata[i], vmc_filesize[i]) != vmc_filesize[i]) abort();
	}
	after = vmc_rng[0];
}

// ---- strings ----
static const char *const vmc_words[] = {"", "player", "weapon_blaster", "player_", "x", "string", "run", "Idle3", "tag0", "g_a", "g_bb", "r_c", "nosuch", "0", "1", "2", "3", "4", "6", "9", "g_*", "?_*", "*", "*a*", "g_", "r_", " g_a", "\tq", "h\303\251llo w\303\266rld", "\377\200\300", "a fifteen chars", "sixteen chars 16", "a string of twenty chars", "bone4", "wall"};
static const char *const vmc_pieces[] = {" ", " ", "  ", "\t", "\n", "\r\n", "\r", "a", "word", "-12.5", "{", "}", "(", ")", "[", "]", ":", ",", ";", "'", "\"", "\"a b\"", "'c d'", "\"a\\n\\t\\\"b\\\\\"", "//", "// x\n", "/* y */", "/*", "/", "\\", "\001", "\303\251", "\377", "$", "^1", "=", "very_long_token_name", ""};
static int tempstring(prvm_prog_t *prog, const char *s) { return PRVM_SetTempString(prog, s, strlen(s)); }
static int word(void) { return vmc_stringofs[below(vmc_numstrings)]; }
static int tokentext(prvm_prog_t *prog)
{
	static char b[VM_TEMPSTRING_MAXSIZE + 200]; int n, len = 0, max = below(40) ? below(60) : VM_TEMPSTRING_MAXSIZE - 30 + below(60);
	if (below(60) == 0) { n = VM_TEMPSTRING_MAXSIZE - 1 - below(3); memset(b, below(2) ? ';' : 'z', n); b[n] = 0; return PRVM_SetTempString(prog, b, n); }
	while (len < max) { const char *p = vmc_pieces[below(sizeof(vmc_pieces) / sizeof(*vmc_pieces))]; if (!*p && max > 100) p = "a "; n = strlen(p); if (!n && !below(4)) break; memcpy(b + len, p, n); len += n; if (!n) max--; }
	if (len > VM_TEMPSTRING_MAXSIZE - 1) len = VM_TEMPSTRING_MAXSIZE - 1;
	b[len] = 0; return PRVM_SetTempString(prog, b, len);
}
/// any string: most from the program, some temporary or of the engine, some that aren't there
static int string(prvm_prog_t *prog)
{
	switch (below(16))
	{
	case 0: case 1: return tokentext(prog);
	case 2: return tempstring(prog, vmc_words[below(sizeof(vmc_words) / sizeof(*vmc_words))]);
	case 3: case 4: return PRVM_KNOWNSTRINGBASE + below(KNOWN + 2);
	case 5: return below(4) ? 0 : below(2) ? -1 - below(100) : below(2) ? prog->stringssize + prog->tempstringsbuf.cursize + below(9) : 0x7ffffff0;
	default: return word();
	}
}

static void vmc_animate(const model_t *model, const frameblend_t *blend, const skeleton_t *skeleton, float *v, float *n, float *s, float *t)
{
	float f = 0, b = 0; int i;
	for (i = 0;i < MAX_FRAMEBLENDS;i++) f += blend[i].lerp * (1 + blend[i].subframe);
	if (skeleton && skeleton->relativetransforms) b = skeleton->relativetransforms[1].m[0][3];
	// (not logged: the C does it twice in a call that gives an edict its first skeleton, with the same result)
	for (i = 0;i < model->surfmesh.num_vertices * 3;i++) { v[i] = model->surfmesh.data_vertex3f[i] + f; n[i] = i + b; s[i] = i - f; t[i] = f + b; }
}
static void models(void)
{
	int i, k;
	static const struct { int type, scenes, bones, tags, surfaces, verts, animated; } kind[MODELS] = {{0}, {mod_brushq3, 0, 0, 0, 6, VERTS, 0}, {mod_alias, 1, 5, 0, 4, 30, 1}, {mod_alias, 1, 0, 3, 2, 24, 1}, {mod_alias, 1, 0, 0, 0, 0, 0}, {mod_sprite, 1, 0, 0, 0, 0, 0}, {mod_alias, 1, 13, 0, 6, VERTS, 1}, {mod_alias, 1, 5, 0, 1, 8, 0}, {mod_alias, 1, 0, 3, 3, 8, 0}, {mod_brushq1, 1, 0, 0, 5, 38, 0}};
	for (i = 0;i < 8;i++)
	{
		strcpy(vmc_scenes[i].name, i == 2 ? "RUN" : i == 5 ? "idle3" : "x"); vmc_scenes[i].firstframe = i * 7; vmc_scenes[i].framecount = i & 1 ? 1 : 1 + below(6); vmc_scenes[i].loop = i & 2; vmc_scenes[i].framerate = i == 3 ? 0 : 5 + i;
	}
	for (i = 0;i < 16;i++) { snprintf(vmc_bones[i].name, sizeof(vmc_bones[i].name), "bone%i", i); vmc_bones[i].parent = i ? below(i + 1) - 1 : -1; }
	for (i = 0;i < 180;i++) { snprintf(vmc_tags[i].name, sizeof(vmc_tags[i].name), "tag%i", i % 3); for (k = 0;k < 12;k++) vmc_tags[i].matrixgl[k] = unit(); }
	for (i = 0;i < 60 * 16 * 7;i++) vmc_poses[i] = (short)rnd();
	strcpy(vmc_textures[0].name, "textures/a"); strcpy(vmc_textures[1].name, "");
	// surface i has vertices 6i .. 6i + 6 and four triangles; the last has just two, and none
	for (i = 0;i < 6;i++)
	{
		msurface_t *s = vmc_surfaces + i; s->texture = vmc_textures + (i == 4); s->num_firstvertex = 6 * i; s->num_vertices = i == 5 ? 2 : 6; s->num_firsttriangle = 4 * i; s->num_triangles = i == 5 ? 0 : 4;
		for (k = 0;k < 3;k++) { s->mins[k] = -(float)below(200); s->maxs[k] = below(200); }
		for (k = 0;k < 12;k++) vmc_elements[12 * i + k] = 6 * i + (k < 3 ? k : below(6)) - (i == 5 ? 6 : 0);
	}
	for (i = 1;i < MODELS;i++)
	{
		model_t *m = vmc_models + i; float **a[7] = {&m->surfmesh.data_vertex3f, &m->surfmesh.data_svector3f, &m->surfmesh.data_tvector3f, &m->surfmesh.data_normal3f, &m->surfmesh.data_texcoordtexture2f, &m->surfmesh.data_texcoordlightmap2f, &m->surfmesh.data_lightmapcolor4f};
		memset(m, 0, sizeof(*m));
		snprintf(m->name, sizeof(m->name), "models/%i", i); m->type = kind[i].type; m->numframes = 8; m->numskins = 2;
		m->animscenes = kind[i].scenes ? vmc_scenes : NULL; m->num_bones = kind[i].bones; m->data_bones = vmc_bones; m->num_tags = kind[i].tags; m->num_tagframes = 60; m->data_tags = vmc_tags; m->num_poses = 60; m->num_posescale = 0.001f; m->data_poses7s = vmc_poses;
		m->num_surfaces = kind[i].surfaces; m->data_surfaces = vmc_surfaces; m->submodelsurfaces_start = i == 9 ? 2 : 0; m->submodelsurfaces_end = kind[i].surfaces;
		m->surfmesh.num_vertices = kind[i].verts; m->surfmesh.data_element3i = vmc_elements; m->surfmesh.isanimated = kind[i].animated; if (kind[i].animated) m->AnimateVertices = vmc_animate;
		// model 7 has no arrays but the last, 8 not all
		for (k = 0;k < 7;k++) { int v; *a[k] = (i == 7 && k < 6) || (i == 8 && (k & 1)) ? NULL : vmc_verts[k][i]; for (v = 0;v < VERTS * 4;v++) vmc_verts[k][i][v] = below(9) ? unit() * 100 : 0; }
	}
}

static void spawned(prvm_prog_t *prog, int i)
{
	int k;
	memset(vmc_fields[vmc_side] + i * NF, 0, NF * 4);
	prog->edicts[i].free = false;
	FLD(i, modelindex) = modelindex();
	for (k = 0;k < 3;k++) { FLD(i, origin + k) = tame(); FLD(i, angles + k) = below(3) ? tame() : 0; FLD(i, mins + k) = -(float)below(60); FLD(i, maxs + k) = below(60); FLD(i, view_ofs + k) = below(60); FLD(i, v_angle + k) = below(3) ? tame() : 0; }
	FLD(i, scale) = below(3) ? 0 : below(6) ? unit() * 3 : rf(); FLD(i, solid) = below(3); FLD(i, pflags) = below(3) ? 0 : below(300); FLD(i, effects) = below(3) ? 0 : (float)below(100);
	FLD(i, frame) = below(9) - 1; FLD(i, frame2) = below(9); FLD(i, frame3) = below(9); FLD(i, frame4) = below(9); FLD(i, lerpfrac) = below(2) ? 0 : unit(); FLD(i, lerpfrac3) = below(3) ? 0 : unit(); FLD(i, lerpfrac4) = below(4) ? 0 : unit();
	FLD(i, frame1time) = below(20); FLD(i, frame2time) = below(20); FLD(i, frame3time) = below(20); FLD(i, frame4time) = below(20);
	FLD(i, skeletonindex) = below(3) ? 0 : below(SKELS + 3) - 1;
	if (!below(4)) { FLI(i, tag_entity) = below(12) ? below(prog->num_edicts) : below(200) - 100; FLD(i, tag_index) = below(9) - 1; }
	if (!below(6)) FLI(i, viewmodelforclient) = below(12) ? below(prog->num_edicts) : 3000;
	// what is searched for
	FLI(i, classname) = below(4) ? word() : string(prog); FLI(i, netname) = below(3) ? 0 : string(prog); FLD(i, health) = below(3) ? below(5) - 1 : rf(); FLD(i, flags) = below(3) ? below(1024) : below(2) ? 0 : rf();
}
static void randomedict(prvm_prog_t *prog) { int i = 1 + below(prog->num_edicts - 1); prog->edicts[i].free = !below(4); if (!prog->edicts[i].free) spawned(prog, i); }

static prvm_builtin_t builtin(int i) { return vmc_side ? vmc_R_table[i] : vmc_C_table[i]; }
static int find_builtin(const char *name) { int i; for (i = 0;i < BUILTINS;i++) if (!strcmp(vmc_names[i], name)) return i; abort(); }

/// frees what the last run has left
static void clear(int side)
{
	int w, i, k, n;
	vmc_side = side;
	for (w = 0;w < PRVM_PROG_MAX;w++)
	{
		prvm_prog_t *p = &vmc_progs[side][w];
		if (p->animatemodel_cache)
		{
			struct animatemodel_cache *a = p->animatemodel_cache;
			if (a->buf_vertex3f) { Mem_Free(a->buf_vertex3f); Mem_Free(a->buf_svector3f); Mem_Free(a->buf_tvector3f); Mem_Free(a->buf_normal3f); }
			Mem_Free(a);
		}
		if (w == 0) for (i = 0;i < 8;i++) if (p->openfiles[i]) vmc_close(p->openfiles[i]);
	}
	for (i = 0;i < 2;i++) for (k = 0;k < 64;k++)
	{
		prvm_stringbuffer_t *b = &vmc_buffers[side][i][k];
		for (n = 0;n < b->num_strings;n++) if (b->strings[n]) Mem_Free(b->strings[n]);
		if (b->strings) Mem_Free(b->strings);
	}
	for (i = 0;i < MAXED;i++) if (vmc_priv[side][i].skeleton.relativetransforms) Mem_Free(vmc_priv[side][i].skeleton.relativetransforms);
	memset(vmc_buffers[side], 0, sizeof(vmc_buffers[side]));
}

static void setup(int side, unsigned long long seed, int edicts, int maxed)
{
	prvm_prog_t *prog; int i, k, *o;
	clear(side);
	vmc_side = side; vmc_which = PRVM_PROG_SERVER; vmc_rng[side] = seed * 0x9E3779B97F4A7C15ull + 88172645463325252ull; vmc_log[side].len = 0; vmc_maxed = maxed; vmc_num_tokens[side] = 0; vmc_open[side] = 0;
	models(); makefiles();
	memset(vmc_progs[side], 0, sizeof(vmc_progs[side])); memset(vmc_globals[side], 0, sizeof(vmc_globals[side])); memset(vmc_edicts[side], 0, sizeof(vmc_edicts[side])); memset(vmc_priv[side], 0, sizeof(vmc_priv[side])); memset(vmc_fields[side], 0, sizeof(vmc_fields[side]));
	memset(vmc_function + side, 0, sizeof(vmc_function[side])); memset(vmc_tempdata[side], 0, sizeof(vmc_tempdata[side])); memset(vmc_tokens[side], 0, sizeof(vmc_tokens[side])); memset(vmc_startpos[side], 0, sizeof(vmc_startpos[side])); memset(vmc_endpos[side], 0, sizeof(vmc_endpos[side])); memset(vmc_model_vertices[side], 0, sizeof(vmc_model_vertices[side]));
	memset(vmc_tokenize_string[side], 0, VM_TEMPSTRING_MAXSIZE); memset(vmc_com_token[side], 0, MAX_INPUTLINE); memset(vmc_stats[side], 0, sizeof(vmc_stats[side]));
	memset(&sv, 0, offsetof(server_t, models)); memset(vmc_long, 'q', sizeof(vmc_long) - 1);
	prog = PROG;
	o = (int *)&prog->fieldoffsets; for (i = 0;i < FIELDS;i++) o[i] = 4 + 3 * i;
	prog->fieldoffsets.chain = seed % 7 ? prog->fieldoffsets.chain : -1;
	o = (int *)&prog->globaloffsets; for (i = 0;i < GLOBALS;i++) o[i] = 128 + 3 * i;
	// (skel_get_bonerel for the server finds these with its own offsets, they are the same global)
	prog->name = "server"; prog->globals.fp = vmc_globals[side]; prog->edicts = vmc_edicts[side]; prog->edictsfields.fp = vmc_fields[side]; prog->entityfields = NF; prog->num_edicts = edicts; prog->max_edicts = maxed; prog->loaded = true;
	prog->xfunction = vmc_function + side; prog->error_cmd = vmc_error; prog->console_cmd = &vmc_cmd;
	for (i = 0;i < MAXED;i++) { prog->edicts[i].fields.fp = vmc_fields[side] + i * NF; prog->edicts[i].priv.server = vmc_priv[side] + i; }
	// strings
	vmc_numstrings = 0; for (i = 0, k = 1;i < (int)(sizeof(vmc_words) / sizeof(*vmc_words));i++) { vmc_stringofs[vmc_numstrings++] = i ? k : 0; strcpy(vmc_const + (i ? k : 0), vmc_words[i]); if (i) k += strlen(vmc_words[i]) + 1; }
	prog->strings = vmc_const; prog->stringssize = k; prog->tempstringsbuf.data = (unsigned char *)vmc_tempdata[side]; prog->tempstringsbuf.maxsize = TEMP;
	prog->knownstrings = vmc_known[side]; prog->knownstrings_flags = vmc_knownflags[side]; prog->numknownstrings = prog->maxknownstrings = KNOWN;
	for (i = 0;i < KNOWN;i++) { vmc_known[side][i] = i == 3 || i == 9 ? NULL : i == 4 ? vmc_long + 600 : i == 5 ? vmc_long : i == 6 ? vmc_long + 617 : vmc_words[i % (sizeof(vmc_words) / sizeof(*vmc_words))]; vmc_knownflags[side][i] = below(8) << 1; }
	// string buffers: 0, 1, 2, 5, 64, 70
	prog->stringbuffersarray.recordsize = sizeof(prvm_stringbuffer_t); prog->stringbuffersarray.numrecordsperarray = 64; prog->stringbuffersarray.numarrays = 2; prog->stringbuffersarray.maxarrays = 2; prog->stringbuffersarray.arrays = vmc_arrays[side]; memset(vmc_flags[side], 0, sizeof(vmc_flags[side]));
	for (i = 0;i < 2;i++) { vmc_arrays[side][i].data = (unsigned char *)vmc_buffers[side][i]; vmc_arrays[side][i].allocflags = vmc_flags[side][i]; }
	vmc_flags[side][0][0] = vmc_flags[side][0][1] = vmc_flags[side][0][2] = vmc_flags[side][0][5] = vmc_flags[side][1][0] = vmc_flags[side][1][6] = 1;
	for (i = 0;i < 6;i++) prog->openfiles[i] = i == 3 ? NULL : readable(below(NFILES));
	// cvars
	vmc_cvars.vars = NULL; vmc_cmd.cvars = &vmc_cvars; vmc_cmd.cvars_flagsmask = CF_CLIENT | CF_SERVER;
	for (i = 0;i < CVARS;i++)
	{
		cvar_t *v = vmc_cvarlist + i; static const char *const values[] = {"", "1", "-2.5", "text", "1e3", "a longer value"}, *const names[] = {"g_a", "g_bb", "r_c", "r_", "x", "player"};
		memset(v, 0, sizeof(*v)); if (i < 6) strcpy(vmc_cvarnames[i], names[i]); else snprintf(vmc_cvarnames[i], sizeof(vmc_cvarnames[i]), "%s_%c%i", i & 1 ? "g" : "cl", 'a' + below(26), i);
		v->name = vmc_cvarnames[i]; v->string = values[below(6)]; v->value = atof(v->string); v->defstring = values[below(6)]; v->description = i & 2 ? "what it does" : ""; v->flags = (below(8) ? CF_CLIENT | CF_SERVER : CF_SHARED & 0) | (below(5) ? 0 : CF_PRIVATE); v->next = vmc_cvars.vars; vmc_cvars.vars = v;
	}
	for (i = 0;i < SKELS;i++)
	{
		skeleton_t *s = &vmc_skels[side][i].s; static const int of[SKELS] = {2, 6, 7, 2};
		s->model = vmc_models + of[i]; s->relativetransforms = vmc_skels[side][i].m; if (i != 2 || (seed & 2)) prog->skeletons[i] = s;
		for (k = 0;k < 16 * 16;k++) ((float *)s->relativetransforms)[k] = k % 16 < 12 ? unit() : k % 16 == 15;
	}
	for (i = 1;i < MODELS;i++) sv.models[i] = i == 5 && (seed & 4) ? NULL : vmc_models + i;
	sv.time = 5 + below(20) + 0.1; gamemode = seed % 5 ? GAME_XONOTIC : GAME_TENEBRAE;
	for (i = 0;i < NG - 128;i++) vmc_globals[side][128 + i] = below(4) ? unit() : rf();
	GLB(time) = 10;
	vm_customstats_last = 32 + below(60); memset(vm_customstats, 0, sizeof(vm_customstats));
	for (i = 32;i < 100;i++) switch (below(5)) { case 0: vm_customstats[i].type = 1; vm_customstats[i].fieldoffset = below(2) ? prog->fieldoffsets.classname : prog->fieldoffsets.netname; i += 3; break; case 1: vm_customstats[i].type = 2; vm_customstats[i].fieldoffset = below(NF); break; case 2: vm_customstats[i].type = 8; vm_customstats[i].fieldoffset = below(NF); break; case 3: vm_customstats[i].type = 5; break; }
	for (i = 1;i < edicts;i++) { if (below(6)) spawned(prog, i); else prog->edicts[i].free = true; }
	// the other programs are the same but for their names
	vmc_progs[side][PRVM_PROG_CLIENT] = *prog; vmc_progs[side][PRVM_PROG_CLIENT].name = "client"; vmc_progs[side][PRVM_PROG_MENU] = *prog; vmc_progs[side][PRVM_PROG_MENU].name = "menu";
}

/// a few things change between calls
static void change(prvm_prog_t *prog)
{
	int i, k; prvm_prog_t *all = vmc_progs[vmc_side];
	#define CVAR(c, n) c.integer = below(n); c.value = c.integer
	if (!below(4)) { CVAR(r_lerpsprites, 2); CVAR(r_lerpmodels, 2); CVAR(sv_gameplayfix_blowupfallenzombies, 2); CVAR(sv_gameplayfix_findradiusdistancetobox, 2); CVAR(mod_alias_supporttagscale, 2); CVAR(cl_viewmodel_scale, 2); cl_viewmodel_scale.value += 0.25f; developer_extra.integer = below(4) == 0; }
	// QuakeC has returned: its temporary strings are gone
	if (!below(8) || all->tempstringsbuf.cursize > TEMP / 2) for (i = 0;i < PRVM_PROG_MAX;i++) all[i].tempstringsbuf.cursize = 0;
	for (k = below(3);k > 0;k--) randomedict(prog);
	if (!below(3)) for (i = 0;i < 9;i++) (&GLB(v_forward))[i] = below(5) ? unit() : rf();
	if (!below(6)) { sv.time = below(100) * 0.35; GLB(time) = sv.time; }
	if (!below(10)) { i = below(8); if (all->openfiles[i]) vmc_close(all->openfiles[i]); all->openfiles[i] = below(8) ? readable(below(NFILES)) : NULL; for (k = 1;k < PRVM_PROG_MAX;k++) all[k].openfiles[i] = all->openfiles[i]; }
	vmc_boxseed = rnd();
}

/// Parameters: e edict, v vector, V small vector, f any float, s string, t text of tokens, m model, k skeleton, b bone, F a chain field, i small number, c g l what is searched for in fields (string, number, flags) and its field,
/// h file, B string buffer, I index in it, n file name, C cvar name, P part of one, S surface, 1 one or not
static const struct { const char *name, *parms; int min, max, often; } vmc_calls[] = {
	{"find", "ec", 3, 3, 4}, {"findfloat", "eg", 3, 3, 3}, {"findflags", "el", 3, 3, 3}, {"findchain", "cF", 2, 3, 2}, {"findchainfloat", "gF", 2, 3, 2}, {"findchainflags", "lF", 2, 3, 2}, {"nextent", "e", 1, 1, 3},
	{"tokenize", "t", 1, 1, 4}, {"tokenize_console", "t", 1, 1, 4}, {"strcat", "ssssssss", 1, 8, 5}, {"strlen", "s", 1, 1, 2},
	{"cvar", "Csssssss", 1, 2, 2}, {"cvar_string", "Csssssss", 1, 2, 2}, {"cvar_defstring", "Csssssss", 1, 2, 2}, {"cvar_description", "Csssssss", 1, 2, 2},
	{"fgets", "h", 1, 1, 4}, {"bufstr_get", "BI", 2, 2, 4}, {"bufstr_set", "BIs", 3, 3, 5}, {"bufstr_add", "Bsi", 3, 3, 5}, {"bufstr_free", "BI", 2, 2, 3}, {"buf_loadfile", "nB", 2, 2, 2}, {"buf_cvarlist", "BPP", 2, 3, 2},
	{"getsurfacenumpoints", "eS", 2, 2, 1}, {"getsurfacenumtriangles", "eS", 2, 2, 1}, {"getsurfacepoint", "eSi", 3, 3, 4}, {"getsurfacepointattribute", "eSii", 4, 4, 5}, {"getsurfacenormal", "eS", 2, 2, 3}, {"getsurfacetexture", "eS", 2, 2, 1}, {"getsurfacenearpoint", "ev", 2, 2, 4}, {"getsurfaceclippedpoint", "eSv", 3, 3, 4}, {"getsurfacetriangle", "eSi", 3, 3, 1},
	{"SV_findradius", "vfF", 2, 3, 3}, {"SV_findbox", "vvF", 2, 3, 2}, {"SV_gettaginfo", "ei", 2, 2, 8},
	{"SV_skel_build", "kemfbb", 6, 6, 4}, {"SV_skel_get_bonerel", "kb", 2, 2, 2}, {"SV_skel_get_boneabs", "kb", 2, 2, 3}, {"SV_skel_set_bone", "kbV", 3, 3, 2}, {"SV_skel_mul_bone", "kbV", 3, 3, 2}, {"SV_skel_mul_bones", "kbbV", 4, 4, 2}, {"SV_frameforname", "ms", 2, 2, 1},
};
enum { CALLS = sizeof(vmc_calls) / sizeof(*vmc_calls), DIRECT = 8 };

static int stringfield(prvm_prog_t *prog) { return below(20) ? (below(3) ? prog->fieldoffsets.classname : prog->fieldoffsets.netname) : below(3) ? below(NF) : below(2) ? -1 - below(1 << 30) : NF + below(1 << 28); }
static void parameters(prvm_prog_t *prog, int n)
{
	int i, k, at = 0; const char *p = vmc_calls[n].parms;
	for (i = OFS_RETURN;i < 28;i++) prog->globals.fp[i] = rf();
	prog->argc = vmc_calls[n].min + below(vmc_calls[n].max - vmc_calls[n].min + 1);
	if (!below(100)) prog->argc = below(9);
	for (i = 0;p[i];i++, at++)
	{
		float *f = prog->globals.fp + OFS_PARM0 + 3 * at; int *d = (int *)f;
		switch (p[i])
		{
		case 'e': *d = below(40) ? below(prog->num_edicts) : below(3000) - 1500; break;
		case 'v': for (k = 0;k < 3;k++) f[k] = below(3) ? tame() : rf(); break;
		case 'V': for (k = 0;k < 3;k++) f[k] = below(6) - 2; break;
		case 's': *d = string(prog); break;
		case 't': *d = below(8) ? tokentext(prog) : string(prog); break;
		case 'c': *d = stringfield(prog); d[3] = below(8) ? word() : string(prog); at++; break;
		case 'g': *d = below(9) ? prog->fieldoffsets.health : stringfield(prog); f[3] = below(8) ? below(6) - 1 : rf(); at++; break;
		case 'l': *d = below(9) ? prog->fieldoffsets.flags : stringfield(prog); f[3] = below(8) ? 1 << below(11) : rf(); at++; break;
		case 'F': *d = below(20) ? prog->fieldoffsets.enemy : below(2) ? -1 : NF + below(1 << 20); break;
		case 'h': f[0] = below(12) ? below(6) + (below(8) ? 0 : 0.5f) : below(2) ? 255 + below(3) : rf(); break;
		case 'B': f[0] = below(12) ? (below(3) ? below(3) : below(3) ? 5 : 64 + 6 * below(2)) : below(2) ? below(200) - 9 : rf(); break;
		case 'I': f[0] = below(12) ? below(300) - 1 : below(9) ? rf() : 999998 + below(4); break;
		case 'n': { char b[4] = {(char)('0' + below(NFILES + 1)), 0}; *d = tempstring(prog, b); break; }
		case 'C': *d = below(12) ? tempstring(prog, vmc_cvarnames[below(CVARS)]) : string(prog); break;
		case 'P': *d = below(3) ? tempstring(prog, vmc_words[19 + below(7)]) : below(2) ? 0 : string(prog); break;
		case 'S': f[0] = below(12) ? below(7) - (below(9) == 0) : rf(); break;
		case 'm': f[0] = modelindex(); break;
		case 'k': f[0] = below(12) ? 1 + below(SKELS) : rf(); break;
		case 'b': f[0] = below(12) ? below(18) - 1 : rf(); break;
		case 'i': f[0] = below(12) ? below(9) - (below(6) == 0) : rf(); break;
		case 'f': f[0] = below(3) ? unit() * 90 : rf(); break;
		}
	}
}

/// what isn't a builtin
static void direct(prvm_prog_t *prog, int n)
{
	int e = below(prog->num_edicts);
	if (n < 3) { if (vmc_side) vmc_R_VM_SV_UpdateCustomStats(NULL, prog->edicts + e, NULL, vmc_stats[1]); else vmc_C_VM_SV_UpdateCustomStats(NULL, prog->edicts + e, NULL, vmc_stats[0]); }
	else if (n < 5)
	{
		matrix4x4_t m; qbool view = below(2);
		if (vmc_side) vmc_R_SV_GetEntityMatrix(prog, prog->edicts + e, &m, view); else vmc_C_SV_GetEntityMatrix(prog, prog->edicts + e, &m, view);
		vmc_floats("entity matrix", m.m[0], 16);
	}
	else
	{
		char b[100]; int i, first = below(4), size = below(4) ? 1 + below(99) : 1; size_t r;
		for (i = 0;i < 8;i++) prog->globals.ip[OFS_PARM0 + 3 * i] = string(prog);
		prog->argc = below(9); memset(b, 0, sizeof(b));
		r = vmc_side ? vmc_R_varstring(prog, first, b, size) : vmc_C_varstring(prog, first, b, size);
		vmc_print("varstring %i \"%s\"\n", (int)r, b);
	}
}

static int differ(const char *what, int index, const void *a, const void *b, size_t size)
{
	const unsigned *x = a, *y = b; size_t i;
	if (!memcmp(a, b, size)) return 0;
	for (i = 0;i < size / 4;i++)
		if (x[i] != y[i] && !((x[i] & 0x7fffffff) > 0x7f800000 && (y[i] & 0x7fffffff) > 0x7f800000))
		{
			snprintf(vmc_failure, sizeof(vmc_failure), "%s %i at byte %i of %i: C %08x (%g), Rust %08x (%g)", what, index, (int)i * 4, (int)size, x[i], ((float *)a)[i], y[i], ((float *)b)[i]); return 1;
		}
	return 0;
}
#define CMP(what, i, a, b, n) if (differ(what, i, a, b, n)) return 1
#define SAME(what, i, a, b, n) if (memcmp(a, b, n)) { snprintf(vmc_failure, sizeof(vmc_failure), "%s %i", what, i); return 1; }
#define EQUAL(a, b) if ((a) != (b)) { snprintf(vmc_failure, sizeof(vmc_failure), "%s: C %li, Rust %li", #a, (long)(a), (long)(b)); return 1; }

/// all state of both sides
static int compare(int whole)
{
	prvm_prog_t *p = vmc_progs[0], *q = vmc_progs[1]; int i, k, n;
	if (vmc_log[0].len != vmc_log[1].len || memcmp(vmc_log[0].text, vmc_log[1].text, vmc_log[0].len))
	{
		size_t j = 0; while (j < vmc_log[0].len && j < vmc_log[1].len && vmc_log[0].text[j] == vmc_log[1].text[j]) j++;
		j -= j < 60 ? j : 60;
		vmc_log[0].text[vmc_log[0].len] = vmc_log[1].text[vmc_log[1].len] = 0;
		snprintf(vmc_failure, sizeof(vmc_failure), "log:\nC    %.900s\nRust %.900s", vmc_log[0].text + j, vmc_log[1].text + j); return 1;
	}
	vmc_log[0].len = vmc_log[1].len = 0;
	if (vmc_rng[0] != vmc_rng[1]) { strcpy(vmc_failure, "a different number of calls"); return 1; }
	CMP("globals", 0, vmc_globals[0], vmc_globals[1], sizeof(vmc_globals[0]));
	EQUAL(p->num_edicts, q->num_edicts); EQUAL(p->tempstringsbuf.cursize, q->tempstringsbuf.cursize); EQUAL(vmc_function[0].builtinsprofile, vmc_function[1].builtinsprofile);
	SAME("tempstrings", 0, vmc_tempdata[0], vmc_tempdata[1], p->tempstringsbuf.cursize);
	SAME("flags of strings", 0, vmc_knownflags[0], vmc_knownflags[1], KNOWN);
	EQUAL(vmc_num_tokens[0], vmc_num_tokens[1]); n = vmc_num_tokens[0];
	CMP("tokens", 0, vmc_tokens[0], vmc_tokens[1], n * 4); CMP("starts of tokens", 0, vmc_startpos[0], vmc_startpos[1], n * 4 + 4 * (n < VM_TEMPSTRING_MAXSIZE / 2)); CMP("ends of tokens", 0, vmc_endpos[0], vmc_endpos[1], n * 4);
	SAME("tokenize_string", 0, vmc_tokenize_string[0], vmc_tokenize_string[1], strlen(vmc_tokenize_string[0]) + 1);
	EQUAL(vmc_com_token_len[0], vmc_com_token_len[1]); SAME("com_token", 0, vmc_com_token[0], vmc_com_token[1], vmc_com_token_len[0] + 1);
	EQUAL(vmc_blocks[0], vmc_blocks[1]); EQUAL(vmc_bytes[0], vmc_bytes[1]);
	CMP("stats", 0, vmc_stats[0], vmc_stats[1], sizeof(vmc_stats[0]));
	for (i = 0;i < p->num_edicts;i++)
	{
		struct edict_engineprivate_s *x = vmc_priv[0] + i, *y = vmc_priv[1] + i;
		if (p->edicts[i].free != q->edicts[i].free) { snprintf(vmc_failure, sizeof(vmc_failure), "edict %i free", i); return 1; }
		CMP("fields of", i, vmc_fields[0] + i * NF, vmc_fields[1] + i * NF, NF * 4);
		CMP("edict framegroupblend", i, x->framegroupblend, y->framegroupblend, sizeof(x->framegroupblend)); CMP("edict frameblend", i, x->frameblend, y->frameblend, sizeof(x->frameblend));
		if (x->skeleton.model != y->skeleton.model || !x->skeleton.relativetransforms != !y->skeleton.relativetransforms) { snprintf(vmc_failure, sizeof(vmc_failure), "edict %i skeleton", i); return 1; }
		if (x->skeleton.relativetransforms) CMP("edict skeleton", i, x->skeleton.relativetransforms, y->skeleton.relativetransforms, x->skeleton.model->num_bones * 64);
	}
	for (i = 0;i < SKELS;i++) CMP("skeletons", i, vmc_skels[0][i].m, vmc_skels[1][i].m, sizeof(vmc_skels[0][0].m));
	for (i = 0;i < 2;i++) for (k = 0;k < 64;k++) if (vmc_flags[0][i][k])
	{
		prvm_stringbuffer_t *a = &vmc_buffers[0][i][k], *b = &vmc_buffers[1][i][k];
		EQUAL(a->num_strings, b->num_strings); EQUAL(a->max_strings, b->max_strings); EQUAL(!a->strings, !b->strings);
		for (n = 0;n < a->num_strings;n++) if (!a->strings[n] != !b->strings[n] || (a->strings[n] && strcmp(a->strings[n], b->strings[n]))) { snprintf(vmc_failure, sizeof(vmc_failure), "buffer %i string %i: C \"%.200s\", Rust \"%.200s\"", i * 64 + k, n, a->strings[n] ? a->strings[n] : "(null)", b->strings[n] ? b->strings[n] : "(null)"); return 1; }
	}
	(void)whole; return 0;
}

static int vmc_counts[CALLS + 1][3]; // calls of each, those that ended in an error, and those that logged
const char *vmc_failure_text(void) { return vmc_failure; }
int vmc_numcalls(void) { return CALLS + 1; }
const char *vmc_count(int i, int *n) { memcpy(n, vmc_counts[i], sizeof(vmc_counts[i])); return i < CALLS ? vmc_calls[i].name : "(not builtins)"; }

/// `only` is -1 or the number of the only builtin to call; returns 1 if something differs
int vmc_test(unsigned long long seed, int steps, int only)
{
	int step, side, n = 0, total = 0, i, pick; volatile int failed;
	unsigned long long s;
	for (i = 0;i < CALLS;i++) total += vmc_calls[i].often;
	if (BUILTINS != CALLS) { snprintf(vmc_failure, sizeof(vmc_failure), "%i builtins are ported, %i tested", (int)BUILTINS, (int)CALLS); return 1; }
	vmc_quiet = 0; setup(0, seed, 40, 64); setup(1, seed, 40, 64);
	if (compare(1)) return 1;
	for (step = 0;step < steps;step++)
	{
		vmc_side = 0; s = vmc_rng[0];
		pick = below(total + DIRECT); for (n = 0;n < CALLS && pick >= vmc_calls[n].often;n++) pick -= vmc_calls[n].often;
		if (only >= 0) n = only;
		for (side = 0;side < 2;side++)
		{
			prvm_prog_t *prog; int left; vmc_side = side; vmc_rng[side] = s; rnd();
			// the server's program most of the time, for its own builtins always
			vmc_which = PRVM_PROG_SERVER; i = below(6); if (n < CALLS && strncmp(vmc_calls[n].name, "SV_", 3)) vmc_which = i == 0 ? PRVM_PROG_MENU : i < 3 ? PRVM_PROG_CLIENT : PRVM_PROG_SERVER;
			change(vmc_progs[side]); prog = PROG; prog->tempstringsbuf = vmc_progs[side]->tempstringsbuf; failed = 0;
			if (n < CALLS) parameters(prog, n);
			left = vmc_open[side];
			if (!setjmp(vmc_jump)) { if (n < CALLS) builtin(find_builtin(vmc_calls[n].name))(prog); else direct(prog, pick); }
			else failed = 1;
			prog = PROG; for (i = 0;i < PRVM_PROG_MAX;i++) vmc_progs[side][i].tempstringsbuf = prog->tempstringsbuf;
			// (the C leaves the file open if there is no such buffer)
			if (side && vmc_open[1] != left) { strcpy(vmc_failure, "a file is left open"); return 1; }
		}
		vmc_counts[n][0]++; vmc_counts[n][1] += failed; vmc_counts[n][2] += vmc_log[0].len != 0;
		if (compare(step % 16 == 0))
		{
			char b[3000]; snprintf(b, sizeof(b), "%s", vmc_failure);
			snprintf(vmc_failure, sizeof(vmc_failure), "step %i, %s of %s (argc %i): %s", step, n < CALLS ? vmc_calls[n].name : "not a builtin", PROG->name, PROG->argc, b); return 1;
		}
	}
	return 0;
}

/// seconds for `rounds` of a builtin as it is called in the game
double vmc_bench(int side, int n, int rounds)
{
	static int ready[2] = {-1, -1}; struct timespec a, b; int i, k; prvm_prog_t *prog; prvm_builtin_t f; const char *q = vmc_calls[n].parms; float parms[28];
	vmc_quiet = 1;
	if (ready[side] != 1)
	{
		setup(side, 8, 1000, MAXED); prog = PROG;
		for (i = 1;i < 1000;i++) { prog->edicts[i].free = i % 7 == 1; FLI(i, tag_entity) = 0; FLD(i, modelindex) = i == 81 ? 1 : 6; FLD(i, scale) = 1; FLD(i, skeletonindex) = 0; FLD(i, frame) = i % 8; FLD(i, lerpfrac) = 0.25f; FLD(i, lerpfrac3) = FLD(i, lerpfrac4) = 0; FLI(i, classname) = vmc_stringofs[i % 5 ? 2 : 1]; FLD(i, health) = i % 3; FLD(i, flags) = i & 0x3ef; FLI(i, viewmodelforclient) = 0; }
	}
	ready[side] = 1; vmc_side = side; vmc_which = PRVM_PROG_SERVER; prog = PROG; f = builtin(find_builtin(vmc_calls[n].name));
	developer_extra.integer = 0; r_lerpmodels.integer = 1; mod_alias_supporttagscale.integer = 1; sv_gameplayfix_blowupfallenzombies.integer = 1; vmc_boxseed = 5; prog->tempstringsbuf.cursize = 0;
	for (i = 0;i < 28;i++) prog->globals.fp[i] = 1;
	prog->argc = vmc_calls[n].max > 3 && vmc_calls[n].min == 1 ? 3 : vmc_calls[n].min;
	// ordinary parameters: something that isn't found, an edict that is there, a model with bones, the first skeleton
	for (i = k = 0;q[i];i++, k++)
	{
		float *v = prog->globals.fp + OFS_PARM0 + 3 * k; int *d = (int *)v;
		switch (q[i])
		{
		case 'e': *d = k || strstr(vmc_calls[n].name, "surface") || strstr(vmc_calls[n].name, "tag") ? 80 + (n & 1) : strstr(vmc_calls[n].name, "nextent") ? 7 : 0; break;
		case 'c': *d = prog->fieldoffsets.classname; d[3] = vmc_stringofs[3]; k++; break; case 'g': *d = prog->fieldoffsets.health; v[3] = 7; k++; break; case 'l': *d = prog->fieldoffsets.flags; v[3] = 16; k++; break;
		case 's': *d = vmc_stringofs[2 + k]; break; case 't': *d = tempstring(prog, "set g_balance 12.5 \"a b\" { x y z } 'q' some more words to come 1 2 3"); break; case 'C': *d = tempstring(prog, vmc_cvarnames[37]); prog->argc = 1; break; case 'P': *d = vmc_stringofs[24]; break;
		case 'n': *d = tempstring(prog, "2"); break; case 'm': v[0] = 2; break; case 'b': case 'I': case 'i': v[0] = 3; break; case 'B': v[0] = 5; break; case 'f': v[0] = 100; break; case 'h': v[0] = 7; break;
		}
	}
	if (!strcmp(vmc_calls[n].name, "bufstr_free")) prog->globals.fp[OFS_PARM1] = 200;
	memcpy(parms, prog->globals.fp, sizeof(parms)); k = prog->tempstringsbuf.cursize;
	if (strstr(vmc_calls[n].name, "loadfile") || strstr(vmc_calls[n].name, "cvarlist")) rounds /= 20;
	if (strstr(vmc_calls[n].name, "bufstr_add") || strstr(vmc_calls[n].name, "loadfile")) { int c = find_builtin("buf_cvarlist"); prog->globals.ip[OFS_PARM1] = vmc_stringofs[12]; prog->globals.fp[OFS_PARM0] = 5; i = prog->argc; prog->argc = 2; builtin(c)(prog); prog->argc = i; memcpy(prog->globals.fp, parms, sizeof(parms)); }
	if (strstr(vmc_calls[n].name, "fgets")) { if (prog->openfiles[7]) vmc_close(prog->openfiles[7]); prog->openfiles[7] = readable(2); rounds = 150; }
	clock_gettime(CLOCK_MONOTONIC, &a);
	for (i = 0;i < rounds;i++) { prog->tempstringsbuf.cursize = k; f(prog); }
	clock_gettime(CLOCK_MONOTONIC, &b);
	return ((b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) * 1e-9) / rounds;
}
