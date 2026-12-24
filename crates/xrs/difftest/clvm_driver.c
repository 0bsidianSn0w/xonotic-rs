// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
// The driver of tests/clvm_diff.rs (see clvm.rs): state for both sides, a stand-in for the QuakeC that is called,
// random parameters for each builtin, and the comparison.

enum { MAXED = 1100, FIELDS = sizeof(((prvm_prog_t *)0)->fieldoffsets) / 4, GLOBALS = sizeof(((prvm_prog_t *)0)->globaloffsets) / 4, NF = 3 * FIELDS + 8, NG = 128 + 3 * GLOBALS, ENTS = 24, TEMPS = 6, SKELS = 4, BUILTINS = sizeof(clvm_names) / sizeof(*clvm_names) };

static float *clvm_fields[2]; static float clvm_globals[2][NG];
static prvm_edict_t clvm_edicts[2][MAXED]; static struct edict_engineprivate_s clvm_priv[2][MAXED];
static entity_render_t clvm_renders[2][MAXED], clvm_temps[2][TEMPS], *clvm_scene[2][MAXED + 64]; static unsigned char clvm_drawn[2][MAXED + 16];
static entity_t clvm_entities[2][ENTS]; static unsigned char clvm_active[2][ENTS]; static scoreboard_t clvm_scores[8];
static mfunction_t clvm_functions[2][8];
static model_t clvm_models[10]; static animscene_t clvm_scenes[8]; static aliasbone_t clvm_bones[16]; static aliastag_t clvm_tags[60 * 3]; static short clvm_poses[60 * 16 * 7];
static struct { skeleton_t s; matrix4x4_t m[16]; } clvm_skels[2][SKELS];
static unsigned long long clvm_rng[2]; static int clvm_depth, clvm_maxed; static char clvm_failure[4000];

static unsigned rnd(void) { unsigned long long x = clvm_rng[clvm_side]; x ^= x << 13; x ^= x >> 7; x ^= x << 17; clvm_rng[clvm_side] = x; return (unsigned)(x >> 24); }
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

static void clvm_recalcview(void)
{
	clvm_print("recalc view\n");
	Matrix4x4_CreateFromQuakeEntity(&r_refdef.view.matrix, cl.csqc_vieworigin[0], cl.csqc_vieworigin[1], cl.csqc_vieworigin[2], cl.csqc_viewangles[0], cl.csqc_viewangles[1], cl.csqc_viewangles[2], 1);
}

#define FLD(ed, name) (clvm_fields[clvm_side][(ed) * NF + prog->fieldoffsets.name])
#define FLI(ed, name) (*(int *)&FLD(ed, name))
#define GLB(name) (clvm_globals[clvm_side][prog->globaloffsets.name])
static float modelindex(void) { return below(12) ? below(16) - 4 + (below(8) ? 0 : 0.4f) : rf(); }

static void spawned(prvm_prog_t *prog, int i)
{
	int k;
	memset(clvm_fields[clvm_side] + i * NF, 0, NF * 4);
	prog->edicts[i].free = false;
	// (as VM_CL_spawn: a new entity has a clean slot)
	FLD(i, modelindex) = modelindex();
	for (k = 0;k < 3;k++)
	{
		FLD(i, origin + k) = tame(); FLD(i, angles + k) = below(3) ? tame() : 0; FLD(i, mins + k) = -(float)below(60); FLD(i, maxs + k) = below(60);
		FLD(i, colormod + k) = below(3) ? 0 : unit(); FLD(i, glowmod + k) = below(3) ? 0 : unit(); FLD(i, modellight_ambient + k) = unit(); FLD(i, modellight_diffuse + k) = unit(); FLD(i, modellight_dir + k) = unit();
	}
	FLD(i, drawmask) = below(3) ? below(8) : 0; FLD(i, scale) = below(3) ? 0 : below(6) ? unit() * 3 : rf(); FLD(i, alpha) = below(2) ? 0 : unit() * 2; FLD(i, solid) = below(3); FLD(i, skin) = below(4) - 1;
	FLD(i, renderflags) = below(3) ? 0 : (float)(rnd() & 0x3fff); FLD(i, effects) = below(3) ? 0 : below(8) ? (float)(1 << below(20)) : rf(); FLD(i, colormap) = below(3) ? 0 : below(300) - 20;
	FLD(i, frame) = below(9) - 1; FLD(i, frame2) = below(9); FLD(i, frame3) = below(9); FLD(i, frame4) = below(9); FLD(i, lerpfrac) = below(2) ? 0 : unit(); FLD(i, lerpfrac3) = below(3) ? 0 : unit(); FLD(i, lerpfrac4) = below(4) ? 0 : unit();
	FLD(i, frame1time) = below(20); FLD(i, frame2time) = below(20); FLD(i, frame3time) = below(20); FLD(i, frame4time) = below(20); FLD(i, shadertime) = below(2) ? 0 : tame();
	FLD(i, userwavefunc_param0) = rf(); FLD(i, userwavefunc_param1) = rf(); FLD(i, userwavefunc_param2) = rf(); FLD(i, userwavefunc_param3) = rf();
	FLD(i, skeletonindex) = below(3) ? 0 : below(SKELS + 3) - 1;
	if (!below(4)) { FLI(i, tag_entity) = below(12) ? below(prog->num_edicts) : below(200) - 100; FLD(i, tag_index) = below(9) - 1; }
	if (!below(3)) FLI(i, think) = below(4); if (!below(3)) FLD(i, nextthink) = below(20); if (!below(3)) FLI(i, predraw) = below(4);
}
static prvm_edict_t *clvm_ed_alloc(prvm_prog_t *prog)
{
	if (prog->num_edicts >= clvm_maxed) clvm_error("no free edicts\n");
	clvm_print("alloc %i\n", prog->num_edicts);
	spawned(prog, prog->num_edicts);
	return prog->edicts + prog->num_edicts++;
}
// the fields move, as when the engine makes room for more edicts
static void movefields(prvm_prog_t *prog)
{
	float *n = malloc((size_t)MAXED * NF * 4); int i;
	memcpy(n, clvm_fields[clvm_side], (size_t)clvm_maxed * NF * 4); memset(clvm_fields[clvm_side], 0x55, (size_t)clvm_maxed * NF * 4); free(clvm_fields[clvm_side]);
	clvm_fields[clvm_side] = n; prog->edictsfields.fp = n;
	for (i = 0;i < MAXED;i++) prog->edicts[i].fields.fp = n + i * NF;
}
static void randomedict(prvm_prog_t *prog) { int i = 1 + below(prog->num_edicts - 1); prog->edicts[i].free = !below(4); if (!prog->edicts[i].free) spawned(prog, i); }

static prvm_builtin_t builtin(int i) { return clvm_side ? clvm_R_table[i] : clvm_C_table[i]; }
static int find_builtin(const char *name) { int i; for (i = 0;i < BUILTINS;i++) if (!strcmp(clvm_names[i], name)) return i; abort(); }

/// stands in for a function of the program: does the things QuakeC could do to the engine's loop
static void clvm_execute(prvm_prog_t *prog, func_t f, const char *error)
{
	int self = *(int *)&GLB(self), i;
	clvm_print("call %i self %i time %08x \"%s\"", f, self, *(int *)&GLB(time), error); clvm_floats("", prog->globals.fp + OFS_PARM0, 1);
	for (i = 0;i < 9;i++) (&GLB(v_forward))[i] = unit();
	prog->globals.fp[OFS_RETURN] = 0;
	prog->globals.ip[OFS_RETURN] = below(20) ? below(prog->num_edicts) : 5000;
	if (clvm_quiet) return;
	switch (below(9))
	{
	case 0: if (self > 0 && self < prog->num_edicts) prog->edicts[self].free = true; break;
	case 1: randomedict(prog); break;
	case 2: GLB(time) = below(20); break;
	case 3: if (prog->num_edicts < clvm_maxed) clvm_ed_alloc(prog); break;
	case 4: movefields(prog); break;
	case 5: if (self > 0 && self < prog->num_edicts) { FLD(self, nextthink) = below(20); FLD(self, modelindex) = modelindex(); } break;
	case 6: *(int *)&GLB(self) = below(9); break;
	case 7: if (clvm_depth < 1) { clvm_depth++; prog->argc = 1; prog->globals.ip[OFS_PARM0] = below(prog->num_edicts); builtin(find_builtin("R_AddEntity"))(prog); clvm_depth--; } break;
	case 8: if (!below(12)) clvm_error("error in QuakeC\n"); break;
	}
}

static void models(void)
{
	int i, k;
	static const struct { int type, scenes, bones, tags; } kind[10] = {{0, 0, 0, 0}, {mod_brushq3, 0, 0, 0}, {mod_alias, 1, 5, 0}, {mod_alias, 1, 0, 3}, {mod_alias, 1, 0, 0}, {mod_sprite, 1, 0, 0}, {mod_alias, 1, 13, 0}, {mod_alias, 1, 5, 0}, {mod_alias, 1, 0, 3}, {mod_brushq1, 1, 0, 0}};
	for (i = 0;i < 8;i++)
	{
		strcpy(clvm_scenes[i].name, i == 2 ? "RUN" : i == 5 ? "idle3" : "x"); clvm_scenes[i].firstframe = i * 7; clvm_scenes[i].framecount = i & 1 ? 1 : 1 + below(6); clvm_scenes[i].loop = i & 2; clvm_scenes[i].framerate = i == 3 ? 0 : 5 + i;
	}
	for (i = 0;i < 16;i++) { snprintf(clvm_bones[i].name, sizeof(clvm_bones[i].name), "bone%i", i); clvm_bones[i].parent = i ? below(i + 1) - 1 : -1; }
	for (i = 0;i < 180;i++) { snprintf(clvm_tags[i].name, sizeof(clvm_tags[i].name), "tag%i", i % 3); for (k = 0;k < 12;k++) clvm_tags[i].matrixgl[k] = unit(); }
	for (i = 0;i < 60 * 16 * 7;i++) clvm_poses[i] = (short)rnd();
	for (i = 1;i < 10;i++)
	{
		model_t *m = clvm_models + i; memset(m, 0, sizeof(*m));
		snprintf(m->name, sizeof(m->name), "models/%i", i); m->type = kind[i].type; m->effects = i == 4 ? EF_NOSHADOW : i == 5 ? EF_ADDITIVE : 0; m->numframes = 8; m->numskins = 2;
		m->animscenes = kind[i].scenes ? clvm_scenes : NULL; m->num_bones = kind[i].bones; m->data_bones = clvm_bones; m->num_tags = kind[i].tags; m->num_tagframes = 60; m->data_tags = clvm_tags; m->num_poses = 60; m->num_posescale = 0.001f; m->data_poses7s = clvm_poses;
		for (k = 0;k < 3;k++) { m->normalmins[k] = -(m->normalmaxs[k] = 10 + i + k); m->yawmins[k] = -(m->yawmaxs[k] = 20 + i + k); m->rotatedmins[k] = -(m->rotatedmaxs[k] = 30 + i + k); }
	}
}

static void setup(int side, unsigned long long seed, int edicts, int maxed)
{
	prvm_prog_t *prog; int i, k, *o; float *g;
	clvm_side = side; clvm_rng[side] = seed * 0x9E3779B97F4A7C15ull + 88172645463325252ull; clvm_clock[side] = 0; clvm_log[side].len = 0; clvm_maxed = maxed;
	prog = CLVM_prog; models();
	for (i = 0;i < 2;i++)
	{
		surfmesh_t *s = &clvm_meshes[side][i].surfmesh;
		// (the memory of the last run is left: the two sides have it from different places)
		(void)s; memset(clvm_meshes[side] + i, 0, sizeof(model_t));
	}
	memset(&cl, 0, sizeof(cl)); memset(&cls, 0, sizeof(cls)); memset(&r_refdef, 0, sizeof(r_refdef)); memset(prog, 0, sizeof(*prog)); memset(&cl_message, 0, sizeof(cl_message));
	memset(clvm_globals[side], 0, sizeof(clvm_globals[side])); memset(clvm_edicts[side], 0, sizeof(clvm_edicts[side])); memset(clvm_priv[side], 0, sizeof(clvm_priv[side]));
	memset(clvm_renders[side], 0, sizeof(clvm_renders[side])); memset(clvm_temps[side], 0, sizeof(clvm_temps[side])); memset(clvm_drawn[side], 0, sizeof(clvm_drawn[side])); memset(clvm_functions[side], 0, sizeof(clvm_functions[side]));
	if (!clvm_fields[side]) clvm_fields[side] = malloc((size_t)MAXED * NF * 4);
	memset(clvm_fields[side], 0, (size_t)MAXED * NF * 4); memset(clvm_long, 'q', sizeof(clvm_long) - 1);
	// the fields the engine reads every frame are next to each other (prvm_fieldorder.c)
	o = (int *)&prog->fieldoffsets; for (i = 0;i < FIELDS;i++) o[i] = 4 + 3 * i;
	prog->fieldoffsets.think = 0; prog->fieldoffsets.nextthink = 1; prog->fieldoffsets.predraw = 2; prog->fieldoffsets.drawmask = 3;
	o = (int *)&prog->globaloffsets; for (i = 0;i < GLOBALS;i++) o[i] = 128 + 3 * i;
	prog->globaloffsets.v_right = prog->globaloffsets.v_forward + 3; prog->globaloffsets.v_up = prog->globaloffsets.v_forward + 6; // (they are in every program; what was there moves)
	for (i = 0;i < GLOBALS;i++) if (o + i != &prog->globaloffsets.v_right && o + i != &prog->globaloffsets.v_up && (o[i] == prog->globaloffsets.v_right || o[i] == prog->globaloffsets.v_up)) o[i] = 100 + 3 * (o[i] == prog->globaloffsets.v_up);
	prog->loaded = true; prog->name = "client"; prog->globals.fp = clvm_globals[side]; prog->edicts = clvm_edicts[side]; prog->edictsfields.fp = clvm_fields[side]; prog->entityfields = NF; prog->num_edicts = edicts; prog->max_edicts = maxed;
	prog->functions = clvm_functions[side]; prog->funcoffsets.CSQC_UpdateView = 5; prog->funcoffsets.CSQC_Ent_Update = 6; prog->funcoffsets.CSQC_Ent_Remove = 7; prog->funcoffsets.CSQC_Ent_Spawn = seed & 1 ? 4 : 0;
	prog->error_cmd = clvm_error; prog->ExecuteProgram = clvm_execute;
	for (i = 0;i < MAXED;i++) { prog->edicts[i].fields.fp = clvm_fields[side] + i * NF; prog->edicts[i].priv.server = clvm_priv[side] + i; }
	for (i = 0;i < SKELS;i++)
	{
		skeleton_t *s = &clvm_skels[side][i].s; static const int of[SKELS] = {2, 6, 7, 2};
		s->model = clvm_models + of[i]; s->relativetransforms = clvm_skels[side][i].m; if (i != 2 || (seed & 2)) prog->skeletons[i] = s;
		for (k = 0;k < 16 * 16;k++) ((float *)s->relativetransforms)[k] = k % 16 < 12 ? unit() : k % 16 == 15;
	}
	cl.csqcrenderentities = clvm_renders[side]; cl.csqcrenderentities_drawn = clvm_drawn[side]; cl.entities = clvm_entities[side]; cl.entities_active = clvm_active[side]; cl.num_entities = cl.max_entities = ENTS; cl.viewentity = below(ENTS);
	cl.scores = seed % 5 ? clvm_scores : NULL; cl.maxclients = 8; for (i = 0;i < 8;i++) clvm_scores[i].colors = 13 * i * i;
	for (i = 1;i < 8;i++) cl.model_precache[i] = i == 5 && (seed & 4) ? NULL : clvm_models + i; for (i = 0;i < 3;i++) cl.csqc_model_precache[i] = clvm_models + 7 + i;
	cl.time = 5 + below(20) + 0.1; for (i = 0;i < MAX_CL_STATS;i++) cl.stats[i] = below(3) ? (int)(rnd() * 5u) : 0x41424344;
	for (i = 0;i < 3;i++) { cl.viewangles[i] = tame(); cl.csqc_vieworigin[i] = tame(); cl.csqc_viewangles[i] = tame(); cl.csqc_vieworiginfromengine[i] = tame(); cl.csqc_viewanglesfromengine[i] = tame(); cl.movement_velocity[i] = tame(); cl.punchangle[i] = unit(); cl.punchvector[i] = unit();
		cl.playerstandmins[i] = -16 - i; cl.playerstandmaxs[i] = 17 + i; cl.playercrouchmins[i] = -15 - i; cl.playercrouchmaxs[i] = 13 + i; }
	cl.onground = below(2); cl.inwater = below(2); cl.intermission = below(4) == 0;
	for (i = 0;i < CL_MAX_USERCMDS;i++) { usercmd_t *c = cl.movecmd + i; c->sequence = below(30) ? 1000 - i : 990; c->buttons = below(300); c->forwardmove = tame(); c->sidemove = tame(); c->upmove = tame(); c->frametime = 0.01 * below(9); c->crouch = below(2); for (k = 0;k < 3;k++) c->viewangles[k] = tame(); }
	cls.servermovesequence = below(2) ? 77u : 4000000001u; cls.protocol = below(5) ? PROTOCOL_DARKPLACES7 : PROTOCOL_NEHAHRAMOVIE;
	for (i = 0;i < ENTS;i++)
	{
		entity_render_t *r = &clvm_entities[side][i].render; memset(clvm_entities[side] + i, 0, sizeof(entity_t)); clvm_active[side][i] = below(2);
		Matrix4x4_CreateFromQuakeEntity(&r->matrix, tame(), tame(), tame(), tame(), tame(), tame(), 1 + unit() / 2); r->alpha = unit(); r->skinnum = below(9);
		for (k = 0;k < 3;k++) { r->colormod[k] = unit(); r->colormap_pantscolor[k] = unit(); r->colormap_shirtcolor[k] = unit(); r->mins[k] = tame(); r->maxs[k] = tame(); r->render_modellight_ambient[k] = unit(); r->render_modellight_diffuse[k] = unit(); }
	}
	for (i = 0;i < 1000;i++) cl.csqc_server2csqcentitynumber[i] = i < 40 && below(2) ? 1 + below(edicts - 1) : 0;
	r_refdef.scene.entities = clvm_scene[side]; r_refdef.scene.maxentities = maxed > 200 ? maxed : 24; r_refdef.scene.tempentities = clvm_temps[side]; r_refdef.scene.maxtempentities = TEMPS;
	g = (float *)palette_rgb_pantscolormap; for (i = 0;i < 48;i++) { palette_rgb_pantscolormap[i / 3][i % 3] = i * 5; palette_rgb_shirtcolormap[i / 3][i % 3] = 250 - i * 3; } (void)g;
	r_refdef.view.frustum_x = 1; r_refdef.view.frustum_y = 0.75f; r_refdef.view.width = 640; r_refdef.view.height = 480; clvm_vid.mode.width = 1920; clvm_vid.mode.height = 1080; clvm_host.realtime = 77.125 + below(100);
	clvm_recalcview();
	for (i = 1;i < edicts;i++) { if (below(6)) spawned(prog, i); else prog->edicts[i].free = true; }
	for (i = 0;i < NG - 128;i++) clvm_globals[side][128 + i] = below(4) ? unit() : rf();
	GLB(time) = 10; *(int *)&GLB(self) = 3;
}

/// a few things change between calls
static void change(prvm_prog_t *prog)
{
	int i; float *f;
	#define CVAR(c, n) c.integer = below(n); c.value = c.integer
	if (!below(4)) { CVAR(r_lerpsprites, 2); CVAR(r_lerpmodels, 2); CVAR(csqc_polygons_defaultmaterial_nocullface, 2); CVAR(cl_noplayershadow, 2); CVAR(sv_gameplayfix_blowupfallenzombies, 2);
		CVAR(sv_gameplayfix_findradiusdistancetobox, 2); CVAR(mod_alias_supporttagscale, 2); CVAR(prvm_statehash, 2); r_fullbright.integer = below(4) == 0; developer_extra.integer = below(4) == 0; }
	if (!below(3)) { r_refdef.scene.numentities = below(4) ? 0 : below(26); r_refdef.scene.numtempentities = 0; for (i = 0;i < 26;i++) clvm_scene[clvm_side][i] = clvm_renders[clvm_side]; }
	if (!below(3)) randomedict(prog);
	if (!below(3)) for (i = 0;i < 9;i++) (&GLB(v_forward))[i] = below(5) ? unit() : rf();
	if (!below(5)) for (f = &GLB(v_forward), i = below(GLOBALS - 4);i < GLOBALS && below(9);i++) { (void)f; if (128 + 3 * i != prog->globaloffsets.self) clvm_globals[clvm_side][128 + 3 * i] = below(3) ? below(70000) - 300 : rf(); }
	if (!below(6)) { cl.time += below(3) * 0.35; GLB(time) = cl.time; }
	if (!below(12)) cl.intermission ^= 1;
	clvm_boxseed = rnd(); prog->polygonbegin_guess2d = below(2);
}

/// Parameters: e edict, v vector, V small vector, f any float, s string, m model, k skeleton, b bone, F field, p property, i small number, S stat, c command, t theme, 1 one or not
static const struct { const char *name, *parms; int min, max, often; } clvm_calls[] = {
	{"R_AddEntities", "i", 1, 1, 8}, {"R_AddEntity", "e", 1, 1, 8}, 
	{"R_PolygonBegin", "si1", 2, 3, 3}, {"R_PolygonVertex", "VVO1", 4, 4, 14}, {"R_PolygonEnd", "", 0, 0, 2},
	{"findradius", "vfF", 2, 3, 3}, {"findbox", "vvF", 2, 3, 2}, {"getinputstate", "c", 1, 1, 2}, {"GetEntity", "ii", 2, 2, 4},
	{"setattachment", "ees", 3, 3, 3}, {"gettagindex", "es", 2, 2, 2}, {"gettaginfo", "ei", 2, 2, 8},
	
	{"skel_build", "kemfbb", 6, 6, 4}, {"skel_get_numbones", "k", 1, 1, 1}, {"skel_get_bonename", "kb", 2, 2, 1}, {"skel_get_boneparent", "kb", 2, 2, 1}, {"skel_find_bone", "ks", 2, 2, 1}, {"skel_get_bonerel", "kb", 2, 2, 2}, {"skel_get_boneabs", "kb", 2, 2, 3},
	{"skel_set_bone", "kbV", 3, 3, 2}, {"skel_mul_bone", "kbV", 3, 3, 2}, {"skel_mul_bones", "kbbV", 4, 4, 2}, {"skel_copybones", "kkbb", 4, 4, 2}, {"frameforname", "ms", 2, 2, 1}, {"frameduration", "mi", 2, 2, 1},
};
enum { CALLS = sizeof(clvm_calls) / sizeof(*clvm_calls), DIRECT = 14 };

static void parameters(prvm_prog_t *prog, int n)
{
	int i, k; const char *p = clvm_calls[n].parms;
	for (i = OFS_RETURN;i < 28;i++) prog->globals.fp[i] = rf();
	prog->argc = clvm_calls[n].min + below(clvm_calls[n].max - clvm_calls[n].min + 1);
	if (!below(100)) prog->argc = below(9);
	for (i = 0;p[i];i++)
	{
		float *f = prog->globals.fp + OFS_PARM0 + 3 * i; int *d = (int *)f;
		switch (p[i])
		{
		case 'e': *d = below(40) ? below(prog->num_edicts) : below(3000) - 1500; break;
		case 'v': for (k = 0;k < 3;k++) f[k] = below(3) ? tame() : rf(); break;
		case 'V': for (k = 0;k < 3;k++) f[k] = below(6) - 2; break;
		case 'O': for (k = 0;k < 3;k++) f[k] = below(12) ? 1 : 0.5f; break;
		case '1': f[0] = below(12) ? 1 : below(2) * 0.5f; break;
		case 's': *d = below(CLVM_STRINGS); break;
		case 'm': f[0] = modelindex(); break;
		case 'k': f[0] = below(12) ? 1 + below(SKELS) : rf(); break;
		case 'b': f[0] = below(12) ? below(18) - 1 : rf(); break;
		case 'F': *d = below(20) ? prog->fieldoffsets.enemy : below(2) ? -1 : 1 << 20; break;
		case 'p': f[0] = below(20) ? (below(3) ? below(37) : below(2) ? 200 + below(13) : 400 + below(3)) : rf(); break;
		case 'i': f[0] = below(12) ? below(20) - 1 : rf(); break;
		case 'S': f[0] = below(12) ? below(MAX_CL_STATS + 6) - 3 : rf(); break;
		case 'c': f[0] = below(4) ? 1000 - below(150) : 990; break;
		case 't': f[0] = below(12) ? below(9) - 1 : rf(); break;
		case 'f': f[0] = below(3) ? unit() * 90 : rf(); break;
		}
	}
	if (!strcmp(clvm_calls[n].name, "R_AddEntities")) { prog->globals.fp[OFS_PARM0] = 1 + below(7); }
}

/// what isn't a builtin
static void direct(prvm_prog_t *prog, int n)
{
	matrix4x4_t m; prvm_vec3_t o = {7, 8, 9}; int e = below(prog->num_edicts), r, i;
	if (n < 6)
	{
		int tag = below(9) - 1; qbool nowhere = !below(3);
		r = clvm_side ? R_CL_GetTagMatrix(prog, &m, prog->edicts + e, tag, nowhere ? NULL : o) : C_CL_GetTagMatrix(prog, &m, prog->edicts + e, tag, nowhere ? NULL : o);
		clvm_print("tag matrix %i", r); clvm_floats("", m.m[0], 16); clvm_floats("", o, 3);
	}
	else if (n < 8)
	{
		qbool view = !below(4);
		if (clvm_side) R_CL_GetEntityMatrix(prog, prog->edicts + e, &m, view); else C_CL_GetEntityMatrix(prog, prog->edicts + e, &m, view);
		clvm_floats("entity matrix", m.m[0], 16);
	}
	else if (n < 9) clvm_print("pitch sign %i\n", clvm_side ? R_CL_GetPitchSign(prog, prog->edicts + e) : C_CL_GetPitchSign(prog, prog->edicts + e));
	else if (n < 11) { double t = below(100) * 0.01; if (clvm_side) R_CSQC_SetGlobals(t); else C_CSQC_SetGlobals(t); }
	else
	{
		clvm_numshorts = below(12); for (i = 0;i < clvm_numshorts;i++) clvm_shorts[i] = below(20) ? (below(3) ? 0 : 0x8000) | (1 + below(45)) : 0;
		cl_message.readcount = 0; cl_message.badread = false; prog->loaded = below(30) != 0;
		if (clvm_side) R_CSQC_ReadEntities(); else C_CSQC_ReadEntities();
		prog->loaded = true;
	}
}

static int differ(const char *what, int index, const void *a, const void *b, size_t size)
{
	const unsigned *x = a, *y = b; size_t i;
	if (!memcmp(a, b, size)) return 0;
	for (i = 0;i < size / 4;i++)
		if (x[i] != y[i] && !((x[i] & 0x7fffffff) > 0x7f800000 && (y[i] & 0x7fffffff) > 0x7f800000))
		{
			snprintf(clvm_failure, sizeof(clvm_failure), "%s %i at byte %i of %i: C %08x (%g), Rust %08x (%g)", what, index, (int)i * 4, (int)size, x[i], ((float *)a)[i], y[i], ((float *)b)[i]); return 1;
		}
	return 0;
}
#define CMP(what, i, a, b, n) if (differ(what, i, a, b, n)) return 1

/// render entities point to skeletons of their own side
static int differ_render(const char *what, int i, const entity_render_t *a, const entity_render_t *b)
{
	static entity_render_t x, y; x = *a; y = *b;
	if (x.skeleton) x.skeleton = (skeleton_t *)((char *)x.skeleton - (char *)clvm_priv[0]); if (y.skeleton) y.skeleton = (skeleton_t *)((char *)y.skeleton - (char *)clvm_priv[1]);
	return differ(what, i, &x, &y, sizeof(x));
}
/// After an error that left addentity half way, the C has a part of the matrix in the entity and the Rust nothing. The
/// program has ended then, and its scene is not drawn.
static void forgive(entity_render_t *a, entity_render_t *b, int n) { int i; for (i = 0;i < n;i++) { b[i].matrix = a[i].matrix; b[i].scale = a[i].scale; } }
static int differ_mesh(const model_t *a, const model_t *b, int n)
{
	const surfmesh_t *x = &a->surfmesh, *y = &b->surfmesh; int v = x->num_vertices, i;
	if (a->num_surfaces != b->num_surfaces || v != y->num_vertices || x->num_triangles != y->num_triangles || x->max_vertices != y->max_vertices || x->num_vertexhashsize != y->num_vertexhashsize) { snprintf(clvm_failure, sizeof(clvm_failure), "mesh %i: sizes", n); return 1; }
	for (i = 0;i < a->num_surfaces;i++) CMP("surface", i, a->data_surfaces + i, b->data_surfaces + i, sizeof(msurface_t));
	if (!v) return 0;
	CMP("vertices", n, x->data_vertex3f, y->data_vertex3f, v * 12); CMP("normals", n, x->data_normal3f, y->data_normal3f, v * 12); CMP("texcoords", n, x->data_texcoordtexture2f, y->data_texcoordtexture2f, v * 8); CMP("lightmap", n, x->data_texcoordlightmap2f, y->data_texcoordlightmap2f, v * 8); CMP("colors", n, x->data_lightmapcolor4f, y->data_lightmapcolor4f, v * 16);
	if (x->num_triangles) CMP("elements", n, x->data_element3i, y->data_element3i, x->num_triangles * 12);
	return 0;
}

/// an edict and what it is attached to, for a failure
static void describe(int i)
{
	prvm_prog_t *prog = clvm_progs[0] + PRVM_PROG_CLIENT; size_t n; int k, depth;
	#define SAY(...) { n = strlen(clvm_failure); snprintf(clvm_failure + n, sizeof(clvm_failure) - n, __VA_ARGS__); }
	clvm_side = 0;
	for (k = 0;k < 2;k++) { const float *m = clvm_renders[k][i].matrix.m[0]; SAY("\n  matrix %g %g %g %g, %g %g %g %g, %g %g %g %g", m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], m[9], m[10], m[11]); }
	for (depth = 0;depth < 6 && i >= 0 && i < clvm_maxed;depth++)
	{
		SAY("\n  edict %i free %i model %g flags %g scale %g angles %g %g %g origin %g %g %g tag %i %g skeleton %g bones %i num_edicts %i", i, prog->edicts[i].free, FLD(i, modelindex), FLD(i, renderflags), FLD(i, scale), FLD(i, angles), FLD(i, angles + 1), FLD(i, angles + 2), FLD(i, origin), FLD(i, origin + 1), FLD(i, origin + 2),
			FLI(i, tag_entity), FLD(i, tag_index), FLD(i, skeletonindex), clvm_priv[0][i].skeleton.relativetransforms != NULL, prog->num_edicts);
		i = FLI(i, tag_entity); if (!i) break;
	}
}

/// all state of both sides
static int compare(int whole)
{
	prvm_prog_t *p = clvm_progs[0] + PRVM_PROG_CLIENT, *q = clvm_progs[1] + PRVM_PROG_CLIENT; client_state_t *a = clvm_cl, *b = clvm_cl + 1; int i;
	if (clvm_log[0].len != clvm_log[1].len || memcmp(clvm_log[0].text, clvm_log[1].text, clvm_log[0].len))
	{
		size_t k = 0; while (k < clvm_log[0].len && k < clvm_log[1].len && clvm_log[0].text[k] == clvm_log[1].text[k]) k++;
		while (k && clvm_log[0].text[k - 1] != '\n') k--;
		clvm_log[0].text[clvm_log[0].len] = clvm_log[1].text[clvm_log[1].len] = 0;
		snprintf(clvm_failure, sizeof(clvm_failure), "log:\nC    %.900s\nRust %.900s", clvm_log[0].text + k, clvm_log[1].text + k); return 1;
	}
	clvm_log[0].len = clvm_log[1].len = 0;
	if (clvm_rng[0] != clvm_rng[1]) { strcpy(clvm_failure, "a different number of calls"); return 1; }
	CMP("globals", 0, clvm_globals[0], clvm_globals[1], sizeof(clvm_globals[0]));
	if (p->num_edicts < 2 || !clvm_fields[0] || p->edicts != clvm_edicts[0] || q->edicts != clvm_edicts[1]) { strcpy(clvm_failure, "nothing to compare"); return 1; }
	if (p->num_edicts != q->num_edicts || p->argc != q->argc) { strcpy(clvm_failure, "num_edicts or argc"); return 1; }
	for (i = 0;i < p->num_edicts;i++)
	{
		struct edict_engineprivate_s *x = clvm_priv[0] + i, *y = clvm_priv[1] + i;
		if (p->edicts[i].free != q->edicts[i].free) { snprintf(clvm_failure, sizeof(clvm_failure), "edict %i free", i); return 1; }
		CMP("fields of", i, clvm_fields[0] + i * NF, clvm_fields[1] + i * NF, NF * 4);
		CMP("edict framegroupblend", i, x->framegroupblend, y->framegroupblend, sizeof(x->framegroupblend)); CMP("edict frameblend", i, x->frameblend, y->frameblend, sizeof(x->frameblend));
		if (x->skeleton.model != y->skeleton.model || !x->skeleton.relativetransforms != !y->skeleton.relativetransforms) { snprintf(clvm_failure, sizeof(clvm_failure), "edict %i skeleton", i); return 1; }
		if (x->skeleton.relativetransforms) CMP("edict skeleton", i, x->skeleton.relativetransforms, y->skeleton.relativetransforms, x->skeleton.model->num_bones * 64);
		if (differ_render("render entity", i, clvm_renders[0] + i, clvm_renders[1] + i)) { describe(i); return 1; }
	}
	for (i = 0;i < TEMPS;i++) if (differ_render("temporary entity", i, clvm_temps[0] + i, clvm_temps[1] + i)) return 1;
	CMP("drawn", 0, clvm_drawn[0], clvm_drawn[1], sizeof(clvm_drawn[0])); CMP("functions", 0, clvm_functions[0], clvm_functions[1], sizeof(clvm_functions[0]));
	CMP("skeletons", 0, clvm_skels[0][0].m, clvm_skels[1][0].m, sizeof(clvm_skels[0][0].m)); CMP("skeletons", 1, clvm_skels[0][1].m, clvm_skels[1][1].m, sizeof(clvm_skels[0][0].m)); CMP("skeletons", 2, clvm_skels[0][2].m, clvm_skels[1][2].m, sizeof(clvm_skels[0][0].m)); CMP("skeletons", 3, clvm_skels[0][3].m, clvm_skels[1][3].m, sizeof(clvm_skels[0][0].m));
	if (clvm_refdef[0].scene.numentities != clvm_refdef[1].scene.numentities || clvm_refdef[0].scene.numtempentities != clvm_refdef[1].scene.numtempentities) { strcpy(clvm_failure, "numentities"); return 1; }
	for (i = 0;i < clvm_refdef[0].scene.numentities;i++)
	{
		entity_render_t *x = clvm_scene[0][i], *y = clvm_scene[1][i]; int temp = x >= clvm_temps[0] && x < clvm_temps[0] + TEMPS;
		if (temp ? x - clvm_temps[0] != y - clvm_temps[1] : x - clvm_renders[0] != y - clvm_renders[1]) { snprintf(clvm_failure, sizeof(clvm_failure), "scene entity %i", i); return 1; }
	}
	{
		static r_refdef_t x, y; x = clvm_refdef[0]; y = clvm_refdef[1]; y.scene.entities = x.scene.entities; y.scene.tempentities = x.scene.tempentities; CMP("refdef", 0, &x, &y, sizeof(x));
	}
	if (p->polygonbegin_numvertices != q->polygonbegin_numvertices || p->polygonbegin_maxvertices != q->polygonbegin_maxvertices || p->polygonbegin_drawflags != q->polygonbegin_drawflags || strcmp(p->polygonbegin_texname, q->polygonbegin_texname)
		|| (p->polygonbegin_model ? p->polygonbegin_model - clvm_meshes[0] : -1) != (q->polygonbegin_model ? q->polygonbegin_model - clvm_meshes[1] : -1)) { strcpy(clvm_failure, "polygon"); return 1; }
	if (p->polygonbegin_numvertices) CMP("polygon", 0, p->polygonbegin_vertexdata, q->polygonbegin_vertexdata, p->polygonbegin_numvertices * 40);
	for (i = 0;i < 2;i++) if (differ_mesh(clvm_meshes[0] + i, clvm_meshes[1] + i, i)) return 1;
	if (whole)
	{
		// (big: not after every call)
		client_state_t *t = malloc(sizeof(*t)); int r;
		*t = *b; t->csqcrenderentities = a->csqcrenderentities; t->csqcrenderentities_drawn = a->csqcrenderentities_drawn; t->entities = a->entities; t->entities_active = a->entities_active;
		r = differ("cl", 0, a, t, sizeof(*t)); free(t); if (r) return 1;
		CMP("entities", 0, clvm_entities[0], clvm_entities[1], sizeof(clvm_entities[0]));
	}
	return 0;
}

static int clvm_counts[CALLS + 1][3]; // calls of each, those that ended in an error, and those that logged
const char *clvm_failure_text(void) { return clvm_failure; }
int clvm_numcalls(void) { return CALLS + 1; }
const char *clvm_count(int i, int *n) { memcpy(n, clvm_counts[i], sizeof(clvm_counts[i])); return i < CALLS ? clvm_calls[i].name : "(not builtins)"; }

/// `only` is -1 or the number of the only builtin to call; returns 1 if something differs
int clvm_test(unsigned long long seed, int steps, int only)
{
	int step, side, n = 0, total = 0, i, pick; volatile int failed;
	unsigned long long s;
	for (i = 0;i < CALLS;i++) total += clvm_calls[i].often;
	if (BUILTINS != CALLS) { snprintf(clvm_failure, sizeof(clvm_failure), "%i builtins are ported, %i tested", (int)BUILTINS, (int)CALLS); return 1; }
	clvm_quiet = 0; setup(0, seed, 40, 64); setup(1, seed, 40, 64);
	if (compare(1)) return 1;
	for (step = 0;step < steps;step++)
	{
		clvm_side = 0; s = clvm_rng[0];
		pick = below(total + DIRECT); for (n = 0;n < CALLS && pick >= clvm_calls[n].often;n++) pick -= clvm_calls[n].often;
		if (only >= 0) n = only;
		for (side = 0;side < 2;side++)
		{
			prvm_prog_t *prog; clvm_side = side; clvm_depth = 0; clvm_rng[side] = s; rnd(); prog = CLVM_prog;
			change(prog); failed = 0;
			if (n < CALLS) parameters(prog, n);
			if (!setjmp(clvm_jump)) { if (n < CALLS) builtin(find_builtin(clvm_calls[n].name))(prog); else direct(prog, pick); }
			else failed = 1;
			CLVM_prog->loaded = true;
		}
		clvm_counts[n][0]++; clvm_counts[n][1] += failed; clvm_counts[n][2] += clvm_log[0].len != 0;
		if (failed) { forgive(clvm_renders[0], clvm_renders[1], 64); forgive(clvm_temps[0], clvm_temps[1], TEMPS); }
		if (compare(step % 16 == 0))
		{
			char b[3000]; snprintf(b, sizeof(b), "%s", clvm_failure);
			snprintf(clvm_failure, sizeof(clvm_failure), "step %i, %s (argc %i): %s", step, n < CALLS ? clvm_calls[n].name : "not a builtin", clvm_progs[0][PRVM_PROG_CLIENT].argc, b); return 1;
		}
	}
	return compare(1);
}

/// seconds for `rounds` of a call as it is in the game
double clvm_bench(int side, int what, int rounds)
{
	enum { FIXED = 6 }; int n;
	static int ready[2] = {-1, -1}; struct timespec a, b; int i, k; prvm_prog_t *prog; prvm_builtin_t f; const char *names[] = {"R_AddEntities", "R_AddEntities", "R_AddEntity", "gettaginfo", "R_PolygonVertex", "findradius"};
	clvm_quiet = 1; if (ready[side] != what) setup(side, 7, 1000, MAXED); ready[side] = what; clvm_side = side; prog = CLVM_prog; n = what < FIXED ? 0 : what - FIXED; f = builtin(find_builtin(what < FIXED ? names[what] : clvm_calls[n].name));
	developer_extra.integer = 0; r_lerpmodels.integer = 1; mod_alias_supporttagscale.integer = 1; clvm_boxseed = 5;
	for (i = 1;i < 1000;i++)
	{
		// nearly all do nothing; a few are drawn, more in the second
		int drawn = i % (what == 1 ? 4 : 40) == 0; prog->edicts[i].free = i % 7 == 1; FLI(i, think) = FLI(i, predraw) = FLI(i, tag_entity) = 0; FLD(i, drawmask) = drawn; FLD(i, modelindex) = 2 + i % 3; FLD(i, scale) = 1; FLD(i, renderflags) = 0; FLD(i, skeletonindex) = 0;
		FLD(i, frame) = i % 8; FLD(i, lerpfrac) = 0.25f; FLD(i, lerpfrac3) = FLD(i, lerpfrac4) = 0;
	}
	for (i = 1;i < 28;i++) prog->globals.fp[i] = 1;
	prog->argc = clvm_calls[n].min;
	for (i = 0;i < CALLS;i++) if (what < FIXED && !strcmp(clvm_calls[i].name, names[what])) prog->argc = clvm_calls[i].min;
	if (what == 2 || what == 3) prog->globals.ip[OFS_PARM0] = 80; if (what == 3) prog->globals.fp[OFS_PARM1] = 2;
	if (what == 4) { int s = prog->argc; prog->argc = 2; prog->globals.ip[OFS_PARM0] = 8; builtin(find_builtin("R_PolygonBegin"))(prog); prog->globals.fp[OFS_PARM0] = 1; prog->argc = s; }
	if (what == 5) prog->globals.fp[OFS_PARM1] = 100;
	if (what >= FIXED)
	{
		const char *q = clvm_calls[n].parms;
		// ordinary parameters: an edict that is there, a model with bones, the first skeleton, the third bone
		for (i = 0;q[i];i++) { float *v = prog->globals.fp + OFS_PARM0 + 3 * i; if (q[i] == 'e') *(int *)v = 80 + i; else if (q[i] == 's') *(int *)v = 3; else v[0] = q[i] == 'm' ? 2 : q[i] == 'b' ? 3 : q[i] == 'c' ? 950 : 1; }
		if (!strcmp(clvm_calls[n].name, "R_PolygonVertex")) rounds = 0;
	}
	clock_gettime(CLOCK_MONOTONIC, &a);
	for (k = 0;k < rounds;k++) { r_refdef.scene.numentities = r_refdef.scene.numtempentities = 0; if (what == 4 && !(k & 63)) prog->polygonbegin_numvertices = 0; f(prog); }
	clock_gettime(CLOCK_MONOTONIC, &b);
	return !rounds ? 0 : ((b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) * 1e-9) / rounds;
}
