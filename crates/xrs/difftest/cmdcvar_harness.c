// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
//
// Behind cmd.c and cvar.c: an engine that only logs, and the entry points of tests/cmdcvar_diff.rs (Cmd_H_*).
// difftest/cmdcvar.rs compiles all of it twice, as the original C (cmdref_*) and with the Rust port (cmdxrs_*); the logs
// must be the same. No files, no network.

#ifdef XRS_RUST
// only the port itself calls these in the engine
#define Cmd_TokenizeString xrs_cmd_tokenize
#define Cmd_PreprocessString xrs_cmd_preprocess
#endif

// ---- the log: a buffer that grows, so nothing gets lost

static char *h_log;
static size_t h_len, h_size;

static void h_put(const char *s, size_t n)
{
	if (h_len + n + 1 > h_size)
	{
		h_size = (h_len + n + 1) * 2;
		h_log = (realloc)(h_log, h_size);
	}
	memcpy(h_log + h_len, s, n);
	h_len += n;
}

static void h_vprintf(const char *tag, const char *f, va_list a)
{
	static char b[1 << 20];
	int n = vsnprintf(b, sizeof(b), f, a);
	h_put(tag, strlen(tag));
	h_put(b, n < (int)sizeof(b) ? n : (int)sizeof(b) - 1);
	h_put("\1", 1);
}
static void h_printf(const char *f, ...) { va_list a; va_start(a, f); h_vprintf("", f, a); va_end(a); }
#define H_LOGGED(name, tag) void name(const char *f, ...) { va_list a; va_start(a, f); h_vprintf(tag, f, a); va_end(a); }
H_LOGGED(Con_Printf, "P:")
H_LOGGED(Con_DPrintf, "D:")
H_LOGGED(SV_BroadcastPrintf, "B:")
H_LOGGED(SV_ClientPrintf, "C:")
void Con_Print(const char *s) { h_printf("p:%s", s); }
void Con_DPrint(const char *s) { h_printf("d:%s", s); }
void Sys_Print(const char *s, size_t n) { h_put("S:", 2); h_put(s, n); }

const char *Cmd_H_Log(size_t *n) { *n = h_len; return h_log; }
void Cmd_H_ClearLog(void) { h_len = 0; }

// ---- memory: freed blocks are filled, and the number of live ones is compared

static long h_blocks;
typedef struct { size_t size; char pad[56]; } h_block;

void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t alignment, const char *filename, int fileline)
{
	h_block *b = (aligned_alloc)(64, (sizeof(h_block) + size + 63) & ~(size_t)63);
	size_t keep = 0;
	b->size = size;
	if (old)
	{
		keep = ((h_block *)old)[-1].size;
		keep = min(keep, size);
		memcpy(b + 1, old, keep);
		_Mem_Free(old, "", 0);
	}
	memset((char *)(b + 1) + keep, 0, size - keep);
	h_blocks++;
	return b + 1;
}
void _Mem_Free(void *data, const char *filename, int fileline)
{
	h_block *b = (h_block *)data - 1;
	if (!data) { h_printf("free of NULL"); return; }
	memset(data, 0xdd, b->size);
	h_blocks--;
	(free)(b);
}
char *_Mem_strdup(mempool_t *pool, const char *s, const char *filename, int fileline)
{
	size_t n = strlen(s) + 1;
	return memcpy(_Mem_Alloc(pool, NULL, n, 16, "", 0), s, n);
}
mempool_t *_Mem_AllocPool(const char *name, unsigned flags, mempool_t *parent, const char *filename, int fileline) { return NULL; }
void _Mem_FreePool(mempool_t **pool, const char *filename, int fileline) {}
mempool_t *tempmempool, *zonemempool;

// ---- the rest of the engine

host_static_t host;
client_static_t cls;
server_t sv;
server_static_t svs;
sys_t sys;
gamemode_t gamemode, com_startupgamegroup;
client_t *host_client;
prvm_prog_t prvm_prog_list[PRVM_PROG_MAX];
prvm_eval_t prvm_badvalue;
qbool prvm_runawaycheck = true;
cvar_t sv_cheats, sv_disablenotify, host_isclient, developer_extra;
static client_t h_client;

void *_Thread_CreateMutex(const char *f, int l) { return &h_blocks; }
int _Thread_LockMutex(void *m, const char *f, int l) { h_put("(", 1); return 0; }
int _Thread_UnlockMutex(void *m, const char *f, int l) { h_put(")", 1); return 0; }
static char *h_input;
char *Sys_ConsoleInput(void) { char *s = h_input; h_input = NULL; return s; }
int Sys_CheckParm(const char *parm) { return 0; }

// files, given by the test
static struct { char *name, *text; } h_files[512];
static int h_numfiles;
void Cmd_H_File(const char *name, const char *text)
{
	h_files[h_numfiles].name = strdup(name);
	h_files[h_numfiles++].text = strdup(text);
}
static int h_findfile(const char *name)
{
	int i;
	for (i = 0; i < h_numfiles; i++)
		if (!strcmp(h_files[i].name, name))
			return i;
	return -1;
}
fssearch_t *FS_Search(const char *pattern, int caseinsensitive, int quiet, const char *packfile)
{
	static fssearch_t s;
	static char *names[1];
	int i = h_findfile(pattern);
	if (i < 0)
		return NULL;
	names[0] = h_files[i].name;
	s.numfilenames = 1;
	s.filenames = names;
	return &s;
}
void FS_FreeSearch(fssearch_t *s) {}
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet, fs_offset_t *size)
{
	int i = h_findfile(path);
	return i < 0 ? NULL : (unsigned char *)_Mem_strdup(pool, h_files[i].text, "", 0);
}
// what is written is one text, however many calls it takes
int FS_Printf(qfile_t *file, const char *f, ...)
{
	static char b[1 << 20];
	va_list a;
	int n;
	va_start(a, f);
	n = vsnprintf(b, sizeof(b), f, a);
	va_end(a);
	h_put(b, n);
	return n;
}

static qbool h_consolecommand(const char *side, const char *text, size_t n)
{
	h_printf("%s:%zu:%s", side, n, text);
	return n % 3 != 0;
}
qbool CL_VM_ConsoleCommand(const char *text, size_t n) { return h_consolecommand("csqc", text, n); }
qbool SV_VM_ConsoleCommand(const char *text, size_t n) { return h_consolecommand("svqc", text, n); }
void CL_ForwardToServer_f(cmd_state_t *cmd) { h_printf("forward:%s", Cmd_Args(cmd) ? Cmd_Args(cmd) : "(none)"); }
void CL_SetInfo(const char *key, const char *value, qbool send, qbool a, qbool b, qbool c) { h_printf("setinfo:%s=%s", key, value); }
const char *PRVM_ChangeEngineString(prvm_prog_t *prog, int i, const char *s) { h_printf("string:%d=%s", i, s); return s; }

// ---- a small game

static void h_bounds(cvar_t *var)
{
	h_printf("callback:%s=%s", var->name, var->string);
	if (var->value < -5)
		Cvar_SetValueQuick(var, -5);
	else if (var->value > 1000)
		Cvar_SetValueQuick(var, 999.25);
}
static cvar_t h_vars[] =
{
	{CF_CLIENT | CF_SERVER, "sv_gravity", "800", "gravity"},
	{CF_CLIENT | CF_SERVER | CF_ARCHIVE, "sensitivity", "3", "mouse speed"},
	{CF_CLIENT | CF_SERVER | CF_ARCHIVE | CF_NOTIFY, "sv_maxspeed", "360", "speed limit * with a star?"},
	{CF_CLIENT | CF_USERINFO | CF_ARCHIVE, "_cl_name", "player", "name"},
	{CF_CLIENT | CF_SERVER | CF_PRIVATE, "rcon_password", "secret", "a password"},
	{CF_CLIENT | CF_SERVER | CF_READONLY, "version", "test \"1\"", "can't be changed"},
	{CF_SERVER, "sv_only", "0", "not for clients"},
	{CF_CLIENT, "cl_only", "0", "not for servers"},
	{CF_CLIENT | CF_SERVER | CF_PERSISTENT, "Upper_Case", "a\\b \"c\" $d", ""},
	{CF_CLIENT | CF_SERVER, "vec", "1 2 3", "an autocvar vector"},
	{CF_CLIENT | CF_SERVER, "flt", "1.5", "an autocvar float"},
	{CF_CLIENT | CF_SERVER, "str", "x", "an autocvar string"},
	{CF_CLIENT | CF_SERVER, "indirect", "sv_gravity", "names another"},
	{CF_CLIENT | CF_SERVER, "x", "", "short"},
	{CF_CLIENT | CF_SERVER, "echo", "1", "the name of a command"},
	{CF_CLIENT | CF_SERVER, "late", "5", "may exist already"},
	{CF_CLIENT | CF_SERVER, "sv_gravity", "1", "twice"},
};
static cvar_t h_live[sizeof(h_vars) / sizeof(h_vars[0])];

static void h_command_f(cmd_state_t *cmd)
{
	int i;
	h_printf("run src %d argc %d", cmd->source, Cmd_Argc(cmd));
	for (i = 0; i < Cmd_Argc(cmd); i++)
		h_printf("[%s]", Cmd_Argv(cmd, i));
	h_printf("args %s line %s", Cmd_Args(cmd) ? Cmd_Args(cmd) : "(none)", cmd->cmdline);
	h_printf("parm %d", Cmd_CheckParm(cmd, "-parm"));
}
// runs its arguments at once, inside of the running command
static int h_depth;
static void h_nested_f(cmd_state_t *cmd)
{
	if (h_depth < 5 && Cmd_Args(cmd))
	{
		h_depth++;
		Cmd_ExecuteString(cmd, Cmd_Args(cmd), strlen(Cmd_Args(cmd)), cmd->source, true);
		h_depth--;
	}
	h_printf("nested done, argc %d", Cmd_Argc(cmd));
}
static void h_insert_f(cmd_state_t *cmd) { Cbuf_InsertText(cmd, Cmd_Argv(cmd, 1)); }

static mdef_t h_defs[3] = {{ev_float, 0}, {ev_vector | DEF_SAVEGLOBAL, 1}, {ev_string, 4}};
static float h_globals[PRVM_PROG_MAX][8];

void Cmd_H_Init(int dedicated, int extra)
{
	int i;
	memset(&cvars_all, 0, sizeof(cvars_all));
	memset(&cvars_null, 0, sizeof(cvars_null));
	memset(&cmd_userdefined_all, 0, sizeof(cmd_userdefined_all));
	memset(&cmd_userdefined_null, 0, sizeof(cmd_userdefined_null));
	memset(&host, 0, sizeof(host));
	memset(h_globals, 0, sizeof(h_globals));
	h_blocks = 0;
	h_input = NULL;
	host_stuffcmdsrun = false;
	cls.state = dedicated ? ca_dedicated : ca_disconnected;
	gamemode = GAME_XONOTIC;
	com_startupgamegroup = GAME_XONOTIC;
	developer_extra.integer = extra;
	host_isclient.integer = extra;
	sv.active = true;
	host_client = &h_client;
	memcpy(h_client.name, "someone", 8);
	com_token[0] = 0;
	com_token_len = 0;
	for (i = 0; i < PRVM_PROG_MAX; i++)
	{
		prvm_prog_list[i].loaded = i != 1;
		prvm_prog_list[i].name = i ? "client" : "server";
		prvm_prog_list[i].globaldefs = h_defs;
		prvm_prog_list[i].globals.fp = h_globals[i];
	}
	Cmd_Init();
	Cmd_AddCommand(CF_SHARED, "zz_last", h_command_f, "sorts last");
	Cmd_AddCommand(CF_CLIENT, "+attack", h_command_f, "fire");
	Cmd_AddCommand(CF_SHARED | CF_SERVER_FROM_CLIENT, "say", h_command_f, "from clients too");
	Cmd_AddCommand(CF_SERVER_FROM_CLIENT, "tell", h_command_f, "from clients only");
	Cmd_AddCommand(CF_CHEAT | CF_SERVER_FROM_CLIENT, "god", h_command_f, "a cheat");
	Cmd_AddCommand(CF_USERINFO, "userinfo", h_command_f, "only the server's");
	Cmd_AddCommand(CF_SHARED, "nested", h_nested_f, "runs its arguments");
	Cmd_AddCommand(CF_SHARED | CF_SERVER_FROM_CLIENT, "Nested2", h_nested_f, "upper case");
	Cmd_AddCommand(CF_SHARED, "insert", h_insert_f, "inserts its argument");
	Cmd_AddCommand(CF_SHARED, "null", NULL, "QuakeC");
	Cvar_Get(&cvars_all, "late", "7.25", CF_CLIENT | CF_SERVER, "created before the engine's");
	for (i = 0; i < (int)(sizeof(h_vars) / sizeof(h_vars[0])); i++)
	{
		h_live[i] = h_vars[i];
		if (i % 3 == 1)
			Cvar_RegisterCallback(&h_live[i], h_bounds);
		Cvar_RegisterVariable(&h_live[i]);
	}
	Cvar_RegisterVirtual(&h_live[0], "g_alias");
	Cvar_RegisterVirtual(&h_live[0], "sv_a_alias");
	Cvar_RegisterVirtual(&h_live[1], "m_speed");
	Cvar_RegisterVirtual(&h_live[1], "");
	Cvar_RegisterVirtual(&h_live[1], "echo");
	Cvar_RegisterVirtual(&h_live[2], "x");
	Cvar_RegisterVirtual(&h_live[7], "cl_alias");
	h_live[9].globaldefindex[0] = 1;
	h_live[10].globaldefindex[0] = 0;
	h_live[11].globaldefindex[2] = 2;
	h_live[11].globaldefindex_stringno[2] = 9;
}

// a cvar of QuakeC, which can't be deleted
void Cmd_H_AutoCvar(const char *name)
{
	cvar_t *var = Cvar_Get(&cvars_all, name, "4 5", CF_CLIENT | CF_SERVER, NULL);
	if (var)
		var->globaldefindex[2] = 1;
}

static void h_buffer(const char *name, llist_t *list)
{
	cmd_input_t *n;
	h_printf("%s:", name);
	List_For_Each_Entry(n, list, cmd_input_t, list)
		h_printf("%d %f %zu %zu %d %s", n->source == cmd_local, n->delay, n->size, n->length, n->pending, n->text);
}

// everything the two files keep. `deep`: all the cvars, too
void Cmd_H_Dump(int deep)
{
	cmd_buf_t *b = host.cbuf;
	cvar_t *v;
	cmd_alias_t *a;
	cmd_function_t *f;
	int i, n = 0;
	h_printf("cbuf %zu wait %d pos %d token %s/%u blocks %ld", b->size, b->wait, b->tokenizebufferpos, com_token, com_token_len, h_blocks);
	h_buffer("start", &b->start);
	h_buffer("deferred", &b->deferred);
	h_buffer("free", &b->free);
	h_put((char *)h_globals, sizeof(h_globals));
	if (!deep)
		return;
	for (v = cvars_all.vars; v; v = v->next)
	{
		h_printf("cvar %s=%s def %s init %s flags %x %08x %d desc %s%s", v->name, v->string, v->defstring, v->initstring ? v->initstring : "(none)", v->flags, *(unsigned *)&v->value, v->integer, v->description, v->description == cvar_dummy_description ? "!" : "");
		for (i = 0; i < v->aliases_size + (v->aliases != NULL); i++)
			h_printf("alias %s", v->aliases[i] ? v->aliases[i] : "(end)");
		h_put((char *)v->globaldefindex, sizeof(v->globaldefindex));
	}
	for (i = 0; i < CVAR_HASHSIZE; i++)
	{
		cvar_hash_t *h;
		for (h = cvars_all.hashtable[i]; h; h = h->next, n++)
			h_printf("%d:%s", i, h->cvar->name);
	}
	h_printf("%d entries", n);
	for (a = cmd_userdefined_all.alias; a; a = a->next)
		h_printf("alias %s=%s %d", a->name, a->value, a->initstate);
	for (f = cmd_userdefined_all.qc_functions; f; f = f->next)
		h_printf("qc %s", f->name);
}

static cmd_state_t *h_cmd(int client) { return client ? cmd_serverfromclient : cmd_local; }
void Cmd_H_AddText(int client, const char *s) { Cbuf_AddText(h_cmd(client), s); }
void Cmd_H_InsertText(int client, const char *s) { Cbuf_InsertText(h_cmd(client), s); }
void Cmd_H_Execute(int client, const char *s) { host.cbuf->tokenizebufferpos = 0; Cmd_ExecuteString(h_cmd(client), s, strlen(s), client ? src_client : src_local, true); }
void Cmd_H_Frame(double dt, const char *input)
{
	host.realtime += dt;
	host.framecount++;
	h_input = (char *)input;
	Cbuf_Frame(host.cbuf);
}
// the command line, then stuffcmds
void Cmd_H_CommandLine(int argc, const char **argv)
{
	sys.argc = argc;
	sys.argv = argv;
	host_stuffcmdsrun = false;
	Cmd_ExecuteString(cmd_local, "stuffcmds", 9, src_local, true);
}
void Cmd_H_Clear(void) { Cbuf_Clear(host.cbuf); }
void Cmd_H_State(int restore) { if (restore) Cmd_RestoreInitState(); else Cmd_SaveInitState(); }
void Cmd_H_AddQC(const char *name) { Cmd_AddCommand(CF_CLIENT | CF_SERVER, strdup(name), NULL, "made by QuakeC"); }
// the engine's own, while the game runs; the newest of a name comes first
static void h_second_f(cmd_state_t *cmd) { h_printf("second %s argc %d", Cmd_Argv(cmd, 0), Cmd_Argc(cmd)); }
void Cmd_H_AddEngine(const char *name) { Cmd_AddCommand(CF_CLIENT | CF_SERVER, strdup(name), h_second_f, "added late"); }
void Cmd_H_ClearQC(void) { Cmd_ClearCSQCCommands(cmd_local); }
void Cmd_H_Write(void) { Cvar_WriteVariables(&cvars_all, NULL); }

static void h_list(const char **l)
{
	int i;
	for (i = 0; l[i]; i++)
		h_printf("list %s", l[i]);
	Mem_Free(l);
}
// everything that takes a name
void Cmd_H_Query(const char *s, unsigned flags)
{
	const char *r;
	cvar_t *v = Cvar_FindVar(&cvars_all, s, flags);
	float f = Cvar_VariableValueOr(&cvars_all, s, -0.5f, flags);
	h_printf("find %s", v ? v->name : "(none)");
	h_printf("value %08x", *(unsigned *)&f);
	v = Cvar_FindVarAfter(&cvars_all, s, flags);
	h_printf("after %s", v ? v->name : "(none)");
	h_printf("string %s def %s desc %s", Cvar_VariableString(&cvars_all, s, flags), Cvar_VariableDefString(&cvars_all, s, flags), Cvar_VariableDescription(&cvars_all, s, flags));
	h_printf("exists %d", Cmd_Exists(cmd_local, s));
	r = Cvar_CompleteVariable(&cvars_all, s, flags); h_printf("%s", r ? r : "(none)");
	r = Cmd_CompleteCommand(cmd_local, s); h_printf("%s", r ? r : "(none)");
	r = Cmd_CompleteAlias(cmd_local, s); h_printf("%s", r ? r : "(none)");
	h_printf("%d %d %d", Cvar_CompleteCountPossible(&cvars_all, s, flags), Cmd_CompleteCountPossible(cmd_local, s), Cmd_CompleteAliasCountPossible(cmd_local, s));
	if (*s)
	{
		// (the original overruns its buffer for an empty name)
		h_list(Cvar_CompleteBuildList(&cvars_all, s, flags));
		h_list(Cmd_CompleteBuildList(cmd_local, s));
		h_list(Cmd_CompleteAliasBuildList(cmd_local, s));
	}
	Cvar_CompleteCvarPrint(&cvars_all, s, flags);
	Cmd_CompleteCommandPrint(cmd_local, s);
	Cmd_CompleteAliasPrint(cmd_local, s);
}
void Cmd_H_SetValue(const char *name, float value) { Cvar_SetValue(&cvars_all, name, value); }
void Cmd_H_Set(const char *name, const char *value) { Cvar_Set(&cvars_all, name, value); }

// expansion outside of a command, with any size of the output
void Cmd_H_Preprocess(const char *args, const char *s, unsigned size, int aliased)
{
	static char out[MAX_INPUTLINE + 16];
	static cmd_alias_t alias = {NULL, "thealias"};
	size_t n;
	host.cbuf->tokenizebufferpos = 0;
	Cmd_TokenizeString(cmd_local, args);
	memset(out, 0x55, sizeof(out));
	n = Cmd_PreprocessString(cmd_local, s, out, size, aliased ? &alias : NULL);
	h_printf("preprocessed %zu", n);
	if (n)
		h_put(out, n + 1);
	if (out[size] != 0x55)
		h_printf("overrun");
	h_printf("token %s", com_token);
}
void Cmd_H_Quote(const char *s, const char *set, size_t size, int putquotes)
{
	static char out[MAX_INPUTLINE + 16];
	memset(out, 0x55, sizeof(out));
	h_printf("quoted %d", Cmd_QuoteString(out, size, s, set, putquotes));
	h_printf("%s", out);
	if (out[size] != 0x55)
		h_printf("overrun");
}

// ---- for the benchmarks

static void h_nothing_f(cmd_state_t *cmd) {}
// about as many as the engine has
void Cmd_H_ManyCommands(int n)
{
	char name[32];
	while (n--)
	{
		dpsnprintf(name, sizeof(name), "cmd_%x", n * 7919 % 4099);
		Cmd_AddCommand(CF_SHARED, strdup(name), h_nothing_f, "nothing");
	}
}

float Cmd_H_BenchFind(const char *const *names, int n, int rounds)
{
	float sum = 0;
	int i;
	while (rounds--)
		for (i = 0; i < n; i++)
			sum += Cvar_FindVar(&cvars_all, names[i], ~0) != NULL;
	return sum;
}
float Cmd_H_BenchValue(const char *const *names, int n, int rounds)
{
	float sum = 0;
	int i;
	while (rounds--)
		for (i = 0; i < n; i++)
			sum += Cvar_VariableValue(&cvars_all, names[i], ~0);
	return sum;
}
void Cmd_H_BenchPreprocess(const char *const *texts, int n, int rounds)
{
	static char out[MAX_INPUTLINE];
	int i;
	while (rounds--)
		for (i = 0; i < n; i++)
			Cmd_PreprocessString(cmd_local, texts[i], out, sizeof(out), NULL);
}

#ifdef XRS_RUST
// what is only safe with the port. Returns how many of the checks failed.
int Cmd_H_Unsafe(void)
{
	int bad = 0;
	char guard = 0x55;
	const char **l;
	cvar_t *v;
	Cmd_H_Init(0, 0);
	l = Cvar_CompleteBuildList(&cvars_all, "", ~0); bad += l[0] != NULL; Mem_Free(l);
	l = Cmd_CompleteBuildList(cmd_local, ""); bad += l[0] != NULL; Mem_Free(l);
	l = Cmd_CompleteAliasBuildList(cmd_local, ""); bad += l[0] != NULL; Mem_Free(l);
	// a part of its own value
	Cvar_Set(&cvars_all, "str", "12 345");
	v = Cvar_FindVar(&cvars_all, "str", ~0);
	Cvar_SetQuick(v, v->string + 3);
	bad += strcmp(v->string, "345") != 0 || v->integer != 345;
	// no room at all
	bad += Cmd_QuoteString(&guard, 0, "x", "$", false) || Cmd_QuoteString(&guard, 0, "x", "$", true) || guard != 0x55;
	// the engine's cvar took the place of the allocated one everywhere
	v = Cvar_FindVar(&cvars_all, "late", ~0);
	bad += v != &h_live[15] || strcmp(v->string, "7.25");
	return bad;
}
#endif
