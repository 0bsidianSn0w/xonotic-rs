// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The end of the reference that difftest/clmain.rs puts together: makes a random client and scene, runs the original C
// and the port on it, and compares all of what they leave, the calls they make, and the next rand().

static unsigned long long clm_rng;
static unsigned rnd(void) { clm_rng = clm_rng * 6364136223846793005ull + 1442695040888963407ull; return clm_rng >> 32; }
static int ri(int n) { return rnd() % (unsigned)n; }
static int one(int n) { return ri(n) == 0; }
static float rf(float a) { return ((int)(rnd() & 0xffffff) - 0x800000) * (a / 0x800000); }
static int clm_plain; // only values as in a game
static float rcoord(void) { if (clm_plain) return rf(4096); switch (ri(24)) { case 0: return 0; case 1: return rf(1e10f); case 2: return rf(40000); case 3: return ri(2000) * 0.125f; case 4: return -0.0f; default: return rf(4096); } }
static float rangle(void) { if (clm_plain) return rf(180); switch (ri(10)) { case 0: return 0; case 1: return ri(9) * 45 - 180; case 2: return rf(1000); case 3: return -0.0f; default: return rf(180); } }
static float rany(void) { union { unsigned u; float f; } v; if (clm_plain || ri(12)) return rcoord(); v.u = rnd(); return v.f; }

static char clm_failure[2048];
static int fail(const char *fmt, ...)
{
	va_list va; if (clm_failure[0]) return 1;
	va_start(va, fmt); vsnprintf(clm_failure, sizeof(clm_failure), fmt, va); va_end(va); return 1;
}
const char *clmain_error_text(void) { return clm_failure; }

// 0 if equal; which NaN it is is up to the compiler
static int same(const char *what, int n, const void *a, const void *b, size_t size)
{
	const unsigned char *x = a, *y = b; size_t i; float f, g; unsigned u, v;
	if (!memcmp(a, b, size)) return 0;
	for (i = 0;i + 4 <= size;i += 4)
	{
		memcpy(&f, x + i, 4); memcpy(&g, y + i, 4); memcpy(&u, x + i, 4); memcpy(&v, y + i, 4);
		if (u != v && !(f != f && g != g)) return fail("%s %d: byte %zu of %zu: C %08x (%g), Rust %08x (%g)", what, n, i, size, u, f, v, g);
	}
	for (;i < size;i++) if (x[i] != y[i]) return fail("%s %d: byte %zu of %zu: C %02x, Rust %02x", what, n, i, size, x[i], y[i]);
	return 0;
}

static int same_entity(const char *what, int n, const entity_t *a, const entity_t *b)
{
	entity_t x, y; entity_state_t *s; int i;
	if (!memcmp(a, b, sizeof(*a))) return 0;
	x = *a; y = *b;
	// padding, which copying field by field leaves alone
	for (i = 0;i < 6;i++) { s = (i & 1 ? &y.state_baseline : &x.state_baseline) + i / 2; memset(s->glowmod + 3, 0, offsetof(entity_state_t, framegroupblend) - offsetof(entity_state_t, glowmod) - 3); }
	if (same(what, n, &x.state_baseline, &y.state_baseline, 3 * sizeof(entity_state_t))) return fail("%s %d states", what, n);
	if (same(what, n, &x.persistent, &y.persistent, sizeof(x.persistent))) return fail("%s %d persistent", what, n);
	return same("render of entity", n, &x.render, &y.render, sizeof(x.render));
}

// clm_result is what the C left, clm what the Rust did
static int same_world(const char *what)
{
	clm_world_t *a = &clm_result, *b = &clm; int i, bad = 0;
	const size_t v = offsetof(client_state_t, viewent), after = v + sizeof(entity_t);
	if (clm_loglen[0] != clm_loglen[1]) bad = fail("log: C %d, Rust %d", clm_loglen[0], clm_loglen[1]);
	bad |= same("log", 0, clm_log[0], clm_log[1], min(clm_loglen[0], clm_loglen[1]) * 4);
	bad |= same("cl", 0, &a->client, &b->client, v) || same("cl after viewent", 0, (char *)&a->client + after, (char *)&b->client + after, sizeof(client_state_t) - after);
	bad |= same_entity("viewent", 0, &a->client.viewent, &b->client.viewent);
	bad |= same("r_refdef", 0, &a->refdef, &b->refdef, sizeof(a->refdef));
	for (i = 0;i < CLM_ENTITIES;i++) bad |= same_entity("entity", i, a->entities + i, b->entities + i);
	for (i = 0;i < CLM_STATICS;i++) bad |= same_entity("static entity", i, a->statics + i, b->statics + i);
	for (i = 0;i < NUM_MESHENTITIES;i++) bad |= same_entity("mesh entity", i, a->mesh + i, b->mesh + i);
	for (i = 0;i < CLM_CSQC;i++) bad |= same("CSQC entity", i, a->csqc + i, b->csqc + i, sizeof(entity_render_t));
	for (i = 0;i < CLM_TEMPS;i++) bad |= same("temporary entity", i, a->temps + i, b->temps + i, sizeof(entity_render_t));
	bad |= same("scene", 0, a->list, b->list, sizeof(a->list));
	for (i = 0;i < CLM_EFFECTS;i++) { memset((char *)&a->effects[i].active + 1, 0, 3); memset((char *)&b->effects[i].active + 1, 0, 3); bad |= same("effect", i, a->effects + i, b->effects + i, sizeof(cl_effect_t)); }
	for (i = 0;i < CLM_BEAMS;i++) bad |= same("beam", i, a->beams + i, b->beams + i, sizeof(beam_t));
	for (i = 0;i < CLM_DLIGHTS;i++) bad |= same("dlight", i, a->dlights + i, b->dlights + i, sizeof(dlight_t));
	bad |= same("the rest", 0, a->styles, b->styles, sizeof(clm_world_t) - offsetof(clm_world_t, styles));
	if (clm_heaplen[0] != clm_heaplen[1]) bad = fail("allocated: C %zu, Rust %zu", clm_heaplen[0], clm_heaplen[1]);
	else bad |= same("allocated", 0, clm_heap[1], clm_heap[0], clm_heaplen[0]);
	if (bad) { char t[1024]; snprintf(t, sizeof(t), "%s", clm_failure); snprintf(clm_failure, sizeof(clm_failure), "%s: %s", what, t); }
	return bad;
}

#define BOTH(what, c, r) do { \
	unsigned seed_ = rnd(); int next_[2]; \
	memcpy(&clm_start, &clm, sizeof(clm)); clm_loglen[0] = clm_loglen[1] = 0; clm_heaplen[0] = clm_heaplen[1] = 0; \
	srand(seed_); clm_side = 0; clm_read = 0; c; next_[0] = rand(); \
	memcpy(&clm_result, &clm, sizeof(clm)); memcpy(&clm, &clm_start, sizeof(clm)); memcpy(clm_heap[1], clm_heap[0], clm_heaplen[0]); \
	srand(seed_); clm_side = 1; clm_read = 0; r; next_[1] = rand(); \
	if (next_[0] != next_[1]) fail("%s: calls of rand()", what); \
	if (same_world(what) || clm_failure[0]) return 1; } while (0)
#define SIDES(f, ...) BOTH(#f, clm_C_##f(__VA_ARGS__), clm_R_##f(__VA_ARGS__))

static void setcvar(cvar_t *c, float v) { c->value = v; c->integer = (int)v; }
static float rcvar(float def)
{
	if (clm_plain ? ri(4) : one(3)) return def;
	switch (ri(clm_plain ? 5 : 8)) { case 0: return 0; case 1: return 1; case 2: return 0.5f; case 3: return def * (ri(8) * 0.5f); case 4: return ri(12); case 5: return -1; case 6: return rf(100); default: return rf(2); }
}

static void clm_setcvars(int defaults)
{
	size_t i;
	for (i = 0;i < sizeof(clm_cvars) / sizeof(*clm_cvars);i++) setcvar(clm_cvars[i].v, defaults ? clm_cvars[i].def : rcvar(clm_cvars[i].def));
	// (the C divides by this)
	setcvar(&clm_cl_lerpexcess, 0); setcvar(&clm_developer_extra, 0);
}

static void clm_state(entity_state_t *s, int number)
{
	int j;
	*s = clm_defaultstate; s->number = number; s->active = clm_plain || ri(12) ? ACTIVE_NETWORK : ri(3); s->time = cl.time - 0.1 + rf(0.1f);
	for (j = 0;j < 3;j++) { s->origin[j] = rany(); s->angles[j] = one(4) ? 0 : rangle(); }
	s->modelindex = one(8) ? 0 : ri(24); s->frame = one(3) ? ri(130) : ri(40);
	s->effects = clm_plain ? (one(6) ? 1 << ri(31) : 0) : one(3) ? rnd() : one(2) ? 0 : 1 << ri(31) | 1 << ri(31);
	s->internaleffects = one(8) ? rnd() : 0;
	s->colormap = one(2) ? 0 : rnd(); s->skin = one(2) ? ri(6) : rnd();
	s->flags = one(3) ? 1 << ri(8) : 0; s->alpha = one(2) ? 255 : rnd(); s->scale = one(2) ? 16 : rnd();
	if (one(6)) { s->tagentity = one(8) ? rnd() % 700 : ri(CLM_ENTITIES); s->tagindex = ri(12); }
	if (one(6)) { s->glowsize = rnd(); s->glowcolor = rnd(); }
	if (one(6)) { for (j = 0;j < 4;j++) s->light[j] = one(3) ? 0 : rnd(); s->lightstyle = ri(40); s->lightpflags = rnd(); }
	for (j = 0;j < 3;j++) { s->colormod[j] = one(2) ? 32 : rnd(); s->glowmod[j] = one(2) ? 32 : rnd(); }
	s->traileffectnum = one(8) ? ri(100) : 0;
}

static void clm_render(entity_render_t *r, int number)
{
	int j;
	r->entitynumber = one(3) ? 0 : number; r->flags = one(2) ? RENDER_LIGHT | RENDER_SHADOW : rnd(); r->model = one(12) ? NULL : clm_models + ri(24); r->effects = one(4) ? rnd() : 0; r->alpha = one(4) ? rf(2) : 1;
	Matrix4x4_CreateFromQuakeEntity(&r->matrix, rcoord(), rcoord(), rcoord(), rangle(), rangle(), rangle(), one(4) ? rf(3) : 1); Matrix4x4_Invert_Simple(&r->inversematrix, &r->matrix);
	for (j = 0;j < 3;j++)
	{
		r->colormod[j] = one(2) ? 1 : rf(2); r->glowmod[j] = one(2) ? 1 : rf(2); r->custommodellight_origin[j] = one(2) ? 0 : rcoord();
		r->custommodellight_ambient[j] = rf(2); r->custommodellight_diffuse[j] = rf(2); r->custommodellight_lightdir[j] = one(3) ? 0 : rf(1);
	}
	if (one(2)) VectorClear(r->custommodellight_origin);
	for (j = 0;j < 2;j++) { r->framegroupblend[j].frame = one(8) ? rnd() : one(3) ? ri(130) : ri(34); r->framegroupblend[j].lerp = one(3) ? j : rf(1); r->framegroupblend[j].start = cl.time - ri(100) * 0.05; }
}

// a new client and scene
static void clm_setup(unsigned long long seed, int plain)
{
	int i, j; client_state_t *c = &cl; r_refdef_scene_t *scene = &r_refdef.scene;
	clm_rng = seed * 0x9e3779b97f4a7c15ull + 12345; clm_failure[0] = 0; clm_plain = plain;
	memset(&clm, 0, sizeof(clm));
	for (i = 0;i < 256;i++) for (j = 0;j < 3;j++) { palette_rgb[i][j] = rnd(); palette_rgb_pantscolormap[i & 15][j] = rnd(); palette_rgb_shirtcolormap[i & 15][j] = rnd(); }
	for (i = 0;i < 24;i++)
	{
		model_t *m = clm_models + i;
		memset(m, 0, sizeof(*m)); memset(clm_textures + i, 0, sizeof(texture_t));
		m->type = i % 4 == 0 ? mod_sprite : i % 4 == 1 ? mod_brushq3 : mod_alias; m->numframes = i % 3 == 0 ? 130 : plain ? 32 : ri(33); m->numskins = ri(5); m->effects = one(3) ? 1 << ri(31) : 0; m->num_bones = ri(6);
		m->name[0] = one(3) ? '*' : 'm'; m->name[1] = '1'; if (ri(3)) m->TraceBox = (void *)&clm_models; m->lit = ri(2); m->soundfromcenter = one(4); m->animscenes = one(8) ? NULL : clm_scenes[i];
		m->data_textures = clm_textures + i; clm_textures[i].basematerialflags = one(2) ? 0 : rnd(); m->sprite.sprnum_type = ri(8); m->brush.isq2bsp = one(2); if (ri(2)) m->brush.LightPoint = (void *)&clm_models; if (ri(2)) m->brushq3.lightgridtexture = (void *)&clm_models;
		for (j = 0;j < 3;j++) { m->normalmins[j] = rf(100); m->normalmaxs[j] = rf(100); m->yawmins[j] = rf(100); m->yawmaxs[j] = rf(100); m->rotatedmins[j] = rf(100); m->rotatedmaxs[j] = rf(100); }
		for (j = 0;j < 130;j++) { animscene_t *a = clm_scenes[i] + j; a->firstframe = ri(500); a->framecount = one(3) ? 1 : 1 + ri(30); a->loop = ri(2); a->framerate = one(5) ? 10 : rf(30) + 31; }
	}
	clm_setcvars(0);
	gamemode = plain ? GAME_XONOTIC : one(4) ? GAME_TENEBRAE : one(3) ? GAME_TRANSFUSION : one(3) ? GAME_NEXUIZ : one(2) ? GAME_GOODVSBAD2 : GAME_NORMAL;
	memset(&cls, 0, sizeof(cls)); cls.state = plain || ri(12) ? ca_connected : ca_disconnected; cls.signon = SIGNONS; cls.protocol = one(4) ? PROTOCOL_QUAKEWORLD : one(8) ? PROTOCOL_NEHAHRAMOVIE : PROTOCOL_DARKPLACES7; cls.demoplayback = one(4); cls.timedemo = one(8);
	noclip_anglehack = one(8); vid.sRGB3D = one(3); clm_contents = one(3) ? rnd() : 0;

	c->time = !plain && one(6) ? ri(20) * 0.01 : ri(100000) * 0.01 + ri(1000) * 0.0001; c->oldtime = c->time - (one(8) ? rf(0.3f) : ri(50) * 0.001); c->realframetime = ri(50) * 0.001;
	c->mtime[1] = c->time - 0.02; c->mtime[0] = c->time + 0.01;
	c->maxclients = 1 + ri(16); c->num_entities = c->maxclients + 1 + ri(CLM_ENTITIES - 17); c->max_entities = CLM_ENTITIES; c->playerentity = 1 + ri(c->maxclients); c->viewentity = ri(5) ? c->playerentity : ri(c->num_entities);
	c->intermission = one(6); c->movement_predicted = ri(2); c->fixangle[0] = one(3); c->fixangle[1] = one(3); c->onground = ri(3); c->oldonground = ri(2); c->nodrift = ri(2);
	c->qw_modelindex_spike = one(3) ? -ri(24) : ri(24); c->qw_modelindex_flag = ri(24); c->qw_num_nails = one(2) ? 0 : ri(20); c->qw_weaponkick = one(2) ? 0 : rf(4);
	for (i = 0;i < c->qw_num_nails;i++) for (j = 0;j < 6;j++) c->qw_nails[i][j] = j < 3 ? rcoord() : rangle();
	for (i = 0;i < 3;i++)
	{
		c->movement_origin[i] = rf(4000); c->viewangles[i] = rangle(); c->velocity[i] = one(5) ? 0 : rf(900); c->punchangle[i] = one(2) ? 0 : rf(20); c->punchvector[i] = one(2) ? 0 : rf(20); c->qw_intermission_origin[i] = rcoord(); c->qw_intermission_angles[i] = rangle();
		for (j = 0;j < 2;j++) { c->mviewangles[j][i] = rf(180); c->mpunchangle[j][i] = rf(20); c->mpunchvector[j][i] = rf(20); c->mvelocity[j][i] = rf(900); c->mviewzoom[j] = rf(1); }
		c->gunangles_prev[i] = rf(180); c->gunangles_highpass[i] = rf(180); c->gunangles_adjustment_highpass[i] = rf(9); c->gunangles_adjustment_lowpass[i] = rf(9);
		c->gunorg_prev[i] = rf(4000); c->gunorg_highpass[i] = rf(40); c->gunorg_adjustment_highpass[i] = rf(9); c->gunorg_adjustment_lowpass[i] = rf(9);
	}
	c->idealpitch = one(3) ? c->viewangles[0] : rf(80); c->pitchvel = one(3) ? 0 : rf(500); c->driftmove = rf(0.5f); c->laststop = one(3) ? c->time : 0; c->cmd.forwardmove = rf(800); c->bob2_smooth = rf(1); c->bobfall_speed = rf(40); c->bobfall_swing = rf(1);
	c->movecmd[0].time = c->time; c->lastongroundtime = c->time - ri(30) * 0.01; c->hitgroundtime = c->time - ri(30) * 0.01; c->calcrefdef_prevtime = c->oldtime + (one(3) ? rf(0.02f) : 0); c->stairsmoothtime = c->oldtime; c->stairsmoothz = rf(4000); c->movevars_stepheight = 31; c->movevars_timescale = one(3) ? rf(2) : 1;
	c->deathfade = one(3) ? rf(1) : 0;
	for (i = 1;i < 24;i++) { c->model_precache[i] = one(12) ? NULL : clm_models + i; c->csqc_model_precache[i] = clm_models + i; }
	c->worldmodel = one(12) ? NULL : clm_models + 1 + 4 * ri(4);
	for (i = 0;i < MAX_CL_STATS;i++) c->stats[i] = one(3) ? 0 : ri(200) - 20;
	c->stats[STAT_HEALTH] = one(6) ? -666 : one(6) ? -2342 : ri(120) - 20; c->stats[STAT_ITEMS] = one(3) ? rnd() : 0;
	for (i = 0;i < NUM_CSHIFTS;i++) { for (j = 0;j < 3;j++) c->cshifts[i].destcolor[j] = ri(256); c->cshifts[i].percent = one(2) ? 0 : rf(300); c->cshifts[i].alphafade = ri(200); }
	for (j = 0;j < 3;j++) v_cshift.destcolor[j] = rf(300); v_cshift.percent = one(2) ? 0 : rf(300);
	for (i = 1;i < 700;i++) c->csqc_server2csqcentitynumber[i] = one(3) ? ri(CLM_CSQC) : 0;
	v_dmg_time = one(2) ? 0 : rf(0.5f); v_dmg_roll = rf(9); v_dmg_pitch = rf(9); cl_punchangle_applied = ri(2);
	Matrix4x4_CreateFromQuakeEntity(&viewmodelmatrix_nobob, rf(4000), rf(4000), rf(4000), rf(90), rf(180), 0, 0.3); Matrix4x4_CreateFromQuakeEntity(&viewmodelmatrix_withbob, rf(4000), rf(4000), rf(4000), rf(90), rf(180), rf(10), 0.3);
	Matrix4x4_CreateFromQuakeEntity(&r_refdef.view.matrix, rf(4000), rf(4000), rf(4000), rf(90), rf(180), rf(10), 1);

	c->scores = one(4) ? NULL : clm.scores; for (i = 0;i < 16;i++) clm.scores[i].colors = ri(256);
	c->entities = clm.entities; c->entities_active = clm.active; c->static_entities = clm.statics; c->effects = clm.effects; c->beams = clm.beams; c->dlights = clm.dlights; c->lightstyle = !plain && one(12) ? NULL : clm.styles; c->brushmodel_entities = clm.brushmodels;
	c->csqcrenderentities = clm.csqc; c->max_csqcrenderentities = CLM_CSQC; c->max_effects = CLM_EFFECTS; c->max_beams = CLM_BEAMS; c->max_dlights = CLM_DLIGHTS; c->max_lightstyle = MAX_LIGHTSTYLES; c->max_static_entities = CLM_STATICS; c->max_brushmodel_entities = CLM_ENTITIES;
	c->num_static_entities = ri(CLM_STATICS + 1); c->num_effects = ri(CLM_EFFECTS + 1); c->num_beams = ri(CLM_BEAMS + 1); c->num_dlights = ri(CLM_DLIGHTS + 1);
	for (i = 0;i < CLM_ENTITIES;i++)
	{
		entity_t *e = clm.entities + i;
		int busy = one(8);
		clm_state(&e->state_baseline, i); clm_state(&e->state_previous, i); clm_state(&e->state_current, i); clm_render(&e->render, i);
		clm.active[i] = plain ? ri(3) != 0 : busy || ri(3) == 0;
		e->render.model = c->model_precache[e->state_current.modelindex]; e->render.decalsystem.maxdecals = ri(9);
		e->render.internaleffects = one(6) ? rnd() : 0; // (the engine never sets this, so its QuakeWorld flags don't show)
		for (j = 0;j < 3;j++) { e->persistent.oldorigin[j] = rcoord(); e->persistent.neworigin[j] = rcoord(); e->persistent.oldangles[j] = rangle(); e->persistent.newangles[j] = rangle(); e->persistent.trail_origin[j] = rcoord(); }
		e->persistent.lerpstarttime = c->time - ri(10) * 0.01; e->persistent.lerpdeltatime = ri(10) * 0.01; e->persistent.muzzleflash = one(6) ? rf(1) : 0; e->persistent.trail_allowed = ri(4) != 0;
	}
	c->viewent = clm.entities[ri(CLM_ENTITIES)]; c->viewent.render.flags |= RENDER_VIEWMODEL; c->viewent.state_current.flags |= RENDER_VIEWMODEL; c->viewent.state_current.number = -1;
	for (i = 0;i < CLM_STATICS;i++) { clm_state(&clm.statics[i].state_baseline, 0); clm_render(&clm.statics[i].render, 0); }
	for (i = 0;i < NUM_MESHENTITIES;i++) clm_render(&clm.mesh[i].render, 0);
	for (i = 0;i < CLM_CSQC;i++) clm_render(clm.csqc + i, i);
	for (i = 0;i < CLM_EFFECTS;i++)
	{
		cl_effect_t *e = clm.effects + i; if (i >= c->num_effects || one(3)) continue;
		e->active = true; for (j = 0;j < 3;j++) e->origin[j] = rcoord(); e->starttime = c->time - ri(200) * 0.01; e->framerate = 1 + ri(20); e->model = clm_models + ri(24); e->startframe = ri(5); e->endframe = e->startframe + 1 + ri(12); e->frame = ri(8); e->frame1time = c->time - 0.2; e->frame2time = c->time - 0.1;
	}
	for (i = 0;i < c->num_beams;i++)
	{
		beam_t *b = clm.beams + i; float size = one(3) ? 1000 : 100;
		b->entity = one(3) ? c->viewentity : ri(9); b->lightning = ri(2); b->model = one(4) ? NULL : clm_models + ri(24); b->endtime = c->time + (one(4) ? -1 : 1);
		for (j = 0;j < 3;j++) { b->start[j] = rf(4000); b->end[j] = one(4) ? b->start[j] : b->start[j] + rf(size); }
	}
	for (i = 0;i < c->num_dlights;i++)
	{
		dlight_t *d = clm.dlights + i; if (one(4)) continue;
		d->radius = d->initialradius = ri(400); d->die = one(3) ? 0 : c->time + rf(2); d->decay = ri(5) * 0.7f; d->intensity = ri(100) * 0.01f; d->style = ri(40) - 1; d->shadow = ri(2); d->corona = rf(1); d->flags = ri(4); d->coronasizescale = 0.25f; d->ambientscale = rf(1); d->diffusescale = rf(1); d->specularscale = rf(1); d->ent = one(2) ? NULL : &clm.entities[1].render;
		if (one(3)) strcpy(d->cubemapname, "cubemaps/7");
		for (j = 0;j < 3;j++) d->initialcolor[j] = d->color[j] = rf(2);
		Matrix4x4_CreateFromQuakeEntity(&d->matrix, rcoord(), rcoord(), rcoord(), rangle(), rangle(), rangle(), 1);
	}
	for (i = 0;i < MAX_LIGHTSTYLES;i++)
	{
		lightstyle_t *l = clm.styles + i; if (i > 12 && ri(4)) continue;
		if (one(8)) l->length = sprintf(l->map, "=%g", ri(300) * 0.01);
		else { l->length = one(4) ? 1 : ri(MAX_STYLESTRING); for (j = 0;j < l->length;j++) l->map[j] = !plain && one(20) ? rnd() : 'a' + ri(26); }
	}
	scene->entities = clm.list; scene->maxentities = !plain && one(6) ? ri(CLM_LIST) : CLM_LIST; scene->tempentities = clm.temps; scene->maxtempentities = one(6) ? ri(CLM_TEMPS) : CLM_TEMPS;
	scene->worldentity = &clm.entities[0].render; scene->worldmodel = c->worldmodel; scene->ambientintensity = one(2) ? 0 : rf(1); scene->lightmapintensity = one(2) ? 1 : rf(2); scene->numlights = one(6) ? MAX_DLIGHTS - ri(9) : 0;
	for (i = 0;i < scene->maxentities && i < 6;i++) scene->entities[scene->numentities++] = one(2) ? clm.csqc + ri(CLM_CSQC) : &clm.statics[ri(CLM_STATICS)].render;
}

static void clm_refdef_args(matrix4x4_t *m, vec3_t angles, vec3_t velocity)
{
	int j;
	Matrix4x4_CreateFromQuakeEntity(m, rcoord(), rcoord(), one(2) ? cl.stairsmoothz + rf(40) : rcoord(), rangle(), rangle(), rangle(), 1);
	for (j = 0;j < 3;j++) { angles[j] = j == 2 && ri(3) ? 0 : rangle(); velocity[j] = one(4) ? 0 : rf(900); }
}

// frames of the engine, one step at a time
int clmain_test_frames(unsigned long long seed, int plain, int frames)
{
	int i; matrix4x4_t m; vec3_t angles, velocity;
	clm_setup(seed, plain);
	for (i = 0;i < frames;i++)
	{
		double step = one(12) ? 0 : ri(40) * 0.001;
		cl.oldtime = cl.time; cl.time += step; cl.realframetime = step; cl_punchangle_applied = ri(2); r_refdef.scene.numentities = min(r_refdef.scene.numentities, ri(4)); r_refdef.scene.numtempentities = 0; r_refdef.scene.numlights = one(6) ? MAX_DLIGHTS - ri(9) : 0;
		if (one(4)) clm_setcvars(0);
		if (one(4)) { clm_contents = one(2) ? 0 : 1 << ri(8); cl.onground = ri(2); cl.stats[STAT_HEALTH] = ri(100) - 30; cl.stats[STAT_ITEMS] = one(2) ? 0 : rnd(); }
		SIDES(CL_DecayLightFlashes);
		SIDES(V_DriftPitch);
		SIDES(V_FadeViewFlashs);
		SIDES(CL_UpdateNetworkCollisionEntities);
		if (one(2)) SIDES(V_CalcRefdef);
		else
		{
			int teleported = one(4), ground = ri(2), jump = one(3), dead = one(4); float height = ri(60) - 10;
			clm_refdef_args(&m, angles, velocity);
			SIDES(V_CalcRefdefUsing, &m, angles, teleported, ground, jump, height, dead, velocity);
		}
		SIDES(CL_UpdateNetworkEntities);
		SIDES(CL_UpdateViewModel);
		if (one(3)) SIDES(CL_UpdateViewEntities);
		{ int mask = one(4) ? rnd() : ENTMASK_ENGINE | ENTMASK_ENGINEVIEWMODELS; SIDES(CSQC_RelinkAllEntities, mask); }
		SIDES(CL_UpdateEntityShading);
	}
	return 0;
}

// the camera alone, with more frames and settings
int clmain_test_view(unsigned long long seed, int plain, int frames)
{
	int i, j; matrix4x4_t m; vec3_t angles, velocity;
	clm_setup(seed, plain);
	clm_refdef_args(&m, angles, velocity);
	for (i = 0;i < frames;i++)
	{
		double step = ri(30) * 0.001; int teleported = one(9), ground = ri(4) != 0, jump = one(5), dead = one(9); float height = ri(3) ? 22 : 8;
		cl.oldtime = cl.time; cl.time += step; cl.movecmd[0].time = cl.time; cl.intermission = one(12); cl_punchangle_applied = one(3);
		if (one(8)) clm_setcvars(one(4));
		if (one(8)) clm_refdef_args(&m, angles, velocity);
		for (j = 0;j < 3;j++) { m.m[j][3] += rf(12); angles[j] += j < 2 ? rf(8) : 0; velocity[j] += rf(60); }
		if (one(12)) v_dmg_time = 0.5f;
		SIDES(V_CalcRefdefUsing, &m, angles, teleported, ground, jump, height, dead, velocity);
	}
	return 0;
}

// what isn't called in every frame
int clmain_test_events(unsigned long long seed, int plain, int count)
{
	int i, j;
	clm_setup(seed, plain);
	for (i = 0;i < count;i++)
	{
		matrix4x4_t m; vec3_t org, end; float f[8]; char cubemap[100]; entity_render_t *made[2]; vec3_t from[2], to[2];
		Matrix4x4_CreateFromQuakeEntity(&m, rcoord(), rcoord(), rcoord(), rangle(), rangle(), rangle(), one(4) ? 1 : rf(4));
		for (j = 0;j < 3;j++) { org[j] = rcoord(); end[j] = rcoord(); }
		for (j = 0;j < 8;j++) f[j] = one(5) ? 0 : rf(3);
		memset(cubemap, 0, sizeof(cubemap)); for (j = one(3) ? 0 : ri(99);j > 0;j--) cubemap[j - 1] = 'a' + ri(26);
		switch (ri(8))
		{
		case 0: case 1:
		{
			entity_render_t *ent = one(2) ? NULL : &clm.entities[ri(9)].render; char *name = one(4) ? NULL : cubemap; float radius = one(9) ? 0 : 1 + ri(500), decay = one(2) ? 0 : ri(900), life = one(3) ? 0 : ri(9) * 0.1f; int style = ri(9) - 1, shadow = ri(2), flags = ri(4);
			SIDES(CL_AllocLightFlash, ent, &m, radius, f[0], f[1], f[2], decay, life, name, style, shadow, f[3], f[4], f[5], f[6], f[7], flags); break;
		}
		case 2: { model_t *model = one(9) ? NULL : clm_models + ri(24); int start = ri(9), frames = ri(12); float rate = ri(20); SIDES(CL_Effect, org, model, start, frames, rate); break; }
		case 3: { double t = rf(100); BOTH("CL_NewTempEntity", made[0] = clm_C_CL_NewTempEntity(t), made[1] = clm_R_CL_NewTempEntity(t)); if (made[0] != made[1]) return fail("CL_NewTempEntity: result"); break; }
		case 4:
		{
			beam_t *b = clm.beams + ri(CLM_BEAMS); for (j = 0;j < 3;j++) { b->start[j] = org[j]; b->end[j] = end[j]; } b->entity = one(2) ? cl.viewentity : 3;
			BOTH("CL_Beam_CalculatePositions", clm_C_CL_Beam_CalculatePositions(b, from[0], to[0]), clm_R_CL_Beam_CalculatePositions(b, from[1], to[1]));
			if (same("beam start", 0, from[0], from[1], 12) || same("beam end", 0, to[0], to[1], 12)) return 1; break;
		}
		case 5: clm_damage[0] = ri(256); clm_damage[1] = one(3) ? clm_damage[0] : ri(256); if (one(4)) clm_damage[0] = 0; VectorCopy(org, clm_damagefrom); SIDES(V_ParseDamage); break;
		case 6: { cl.oldtime = cl.time; cl.time += ri(9) * 0.01; SIDES(CL_DecayLightFlashes); clm_contents = one(2) ? 0 : rnd(); cl.stats[STAT_ITEMS] = rnd(); vid.sRGB3D = ri(2); if (one(2)) clm_setcvars(one(2)); SIDES(V_CalcViewBlend); break; }
		case 7: clm_setup(seed * 1000 + i, plain); break;
		}
	}
	// these leave pointers to memory that the next allocation reuses, so they come last
	{ int n = CLM_CSQC + ri(900); SIDES(CL_ExpandCSQCRenderEntities, n); }
	SIDES(CL_ClearState);
	return 0;
}

// seconds for `rounds` calls: a client with all settings as they are by default, in a map with things in it
double clmain_bench(int side, int what, int rounds)
{
	struct timespec a, b; int i; matrix4x4_t m; vec3_t angles = {10, 20, 0}, velocity = {300, 200, 0};
	clm_setup(4, 1); clm_setcvars(1); clm_quiet = 1; clm_side = side;
	gamemode = GAME_XONOTIC; cls.state = ca_connected; cls.demoplayback = false; cls.protocol = PROTOCOL_DARKPLACES7; cl.intermission = 0; cl.num_entities = 250; cl.lightstyle = clm.styles; vid.sRGB3D = false;
	r_refdef.scene.numlights = 0; r_refdef.scene.maxentities = CLM_LIST; r_refdef.scene.maxtempentities = CLM_TEMPS; r_refdef.scene.numentities = 0; cl.worldmodel->lit = true; cl.worldmodel->brush.LightPoint = (void *)&clm_models; cl.worldmodel->brushq3.lightgridtexture = NULL;
	// (the Rust's stub for tags prints, the C's doesn't)
	for (i = 0;i < CLM_ENTITIES;i++) clm.entities[i].state_current.tagentity = clm.entities[i].state_previous.tagentity = 0;
	// parts of relinking
	if (what >= 6)
	{
		if (what != 6) cl.num_beams = 0;
		if (what != 7) cl.num_static_entities = cl.num_effects = 0;
		if (what != 8) cl.num_entities = 1;
		if (what != 9) { cl.num_dlights = 0; memset(clm.styles, 0, sizeof(clm.styles)); }
		what = 0;
	}
	if (what == 5) { memset(clm.active, 0, sizeof(clm.active)); for (i = 1;i < 250;i += 17) clm.active[i] = 1; what = 1; }
	Matrix4x4_CreateFromQuakeEntity(&m, 100, 200, 300, 0, 20, 0, 1);
	clm_C_CSQC_RelinkAllEntities(3);
#define ROUNDS(f, ...) do { clock_gettime(CLOCK_MONOTONIC, &a); if (side) for (i = 0;i < rounds;i++) { RESET clm_R_##f(__VA_ARGS__); } else for (i = 0;i < rounds;i++) { RESET clm_C_##f(__VA_ARGS__); } clock_gettime(CLOCK_MONOTONIC, &b); } while (0)
#define RESET r_refdef.scene.numentities = r_refdef.scene.numlights = r_refdef.scene.numtempentities = 0;
	switch (what)
	{
	case 0: ROUNDS(CSQC_RelinkAllEntities, 3); break;
	case 1: ROUNDS(CL_UpdateNetworkEntities); break;
#undef RESET
#define RESET
	case 2: ROUNDS(CL_UpdateEntityShading); break;
#undef RESET
#define RESET cl.oldtime = cl.time; cl.time += 0.004;
	case 3: ROUNDS(V_CalcRefdefUsing, &m, angles, false, true, false, 22, false, velocity); break;
	case 4: ROUNDS(V_CalcViewBlend); break;
	}
	clm_quiet = 0; clm_side = 0;
	return (b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) * 1e-9;
}
