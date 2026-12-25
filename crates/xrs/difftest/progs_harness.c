// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// What prvm_edict.c needs from the rest of the engine, and drivers for tests/progs_diff.rs. Compiled twice behind
// prvm_edict.c (see progs.rs): with the original C and with the XRS_RUST side. P(x) is the prefix of that build.
// Raised errors go into the log and end the driver.
#include <setjmp.h>
#include <stdarg.h>

// ---- memory: a list per pool, with a guard behind each block ----
typedef struct tmem_s { struct tmem_s *prev, *next; size_t size; size_t magic; } tmem_t;
typedef struct tpool_s { tmem_t head; } tpool_t;
static tpool_t t_pools[PRVM_PROG_MAX], t_temp = {{&t_temp.head, &t_temp.head}};
mempool_t *tempmempool = (mempool_t *)&t_temp;
void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t align, const char *file, int line)
{
	tpool_t *p = (tpool_t *)pool;
	tmem_t *m;
	if (!size)
		return NULL;
	m = calloc(1, sizeof(*m) + size + 8);
	m->size = size;
	m->magic = 0x1234567;
	memset((char *)(m + 1) + size, 0xA5, 8);
	if (old)
	{
		memcpy(m + 1, old, min(size, ((tmem_t *)old)[-1].size));
		_Mem_Free(old, file, line);
	}
	m->next = p->head.next; m->prev = &p->head; m->next->prev = m; p->head.next = m;
	return m + 1;
}
void _Mem_Free(void *data, const char *file, int line)
{
	tmem_t *m = (tmem_t *)data - 1;
	int i;
	if (m->magic != 0x1234567)
		abort();
	for (i = 0;i < 8;i++)
		if (((unsigned char *)data)[m->size + i] != 0xA5)
		{
			fprintf(stderr, "write behind a block of %s:%i\n", file, line);
			abort();
		}
	m->magic = 0;
	m->prev->next = m->next; m->next->prev = m->prev;
	free(m);
}
void _Mem_FreePool(mempool_t **pool, const char *file, int line)
{
	tpool_t *p = (tpool_t *)*pool;
	while (p && p->head.next != &p->head)
		_Mem_Free(p->head.next + 1, file, line);
	*pool = NULL;
}
void Mem_ExpandableArray_NewArray(memexpandablearray_t *l, mempool_t *mempool, size_t recordsize, int numrecordsperarray) { memset(l, 0, sizeof(*l)); }
size_t Mem_ExpandableArray_IndexRange(const memexpandablearray_t *l) { return 0; }
void *Mem_ExpandableArray_RecordAtIndex(const memexpandablearray_t *l, size_t index) { return NULL; }

// ---- files ----
/// what prvm_diff.rs sets (Config in progs_common/mod.rs)
typedef struct t_config_s
{
	int neverinsameframe; float startuptime;
	int developer, coverage, statementprofiling, timeprofiling, traceqc, breakpointdump, errordump, interpret;
	unsigned seed;
	double servertime;
	const char *ignore_classnames;
	const unsigned char *lno; fs_offset_t lnosize;
}
t_config_t;
static t_config_t t_config;
static const char *t_files[2]; // common.*.po, <progs>.*.po
static char *t_out; static size_t t_outlen, t_outmax;
fs_offset_t FS_Write(qfile_t *f, const void *data, size_t n)
{
	if (t_outlen + n > t_outmax)
		t_out = realloc(t_out, t_outmax = (t_outlen + n) * 2);
	memcpy(t_out + t_outlen, data, n);
	t_outlen += n;
	return n;
}
int FS_Print(qfile_t *f, const char *msg) { return FS_Write(f, msg, strlen(msg)); }
int FS_Printf(qfile_t *f, const char *format, ...)
{
	static char b[65536]; va_list a; int n;
	va_start(a, format); n = vsnprintf(b, sizeof(b), format, a); va_end(a);
	return FS_Write(f, b, n);
}
int FS_Close(qfile_t *f) { return 0; }
qfile_t *FS_OpenRealFile(const char *filepath, const char *mode, qbool quiet) { return (qfile_t *)&t_out; }
void FS_StripExtension(const char *in, char *out, size_t size_out) { dp_strlcpy(out, in, size_out); }
unsigned char *FS_LoadFile(const char *path, mempool_t *pool, qbool quiet, fs_offset_t *filesizepointer)
{
	if (strstr(path, ".lno"))
	{
		if (!t_config.lno)
			return NULL;
		*filesizepointer = t_config.lnosize;
		return memcpy(Mem_Alloc(pool, t_config.lnosize + 1), t_config.lno, t_config.lnosize);
	}
	const char *s = !strstr(path, ".po") ? NULL : t_files[strncmp(path, "common", 6) != 0];
	return s ? memcpy(Mem_Alloc(pool, strlen(s) + 1), s, strlen(s) + 1) : NULL;
}

// ---- cvars: a list, enough for autocvars ----
static cvar_state_t t_cvarstate;
static cmd_state_t t_cmd;
cvar_t *Cvar_FindVar(cvar_state_t *cvars, const char *name, unsigned flags)
{
	cvar_t *v;
	for (v = cvars->vars;v;v = v->next)
		if (!strcmp(v->name, name))
			return v;
	return NULL;
}
cvar_t *Cvar_Get(cvar_state_t *cvars, const char *name, const char *value, unsigned flags, const char *description)
{
	cvar_t *v = calloc(1, sizeof(*v));
	v->name = strdup(name); v->string = strdup(value); v->value = atof(value); v->integer = (int)v->value;
	v->next = cvars->vars;
	return cvars->vars = v;
}
qbool Cvar_Readonly(cvar_t *var, const char *cmd_name) { Con_Printf("%s asks for %s\n", cmd_name, var->name); return !strcmp(var->name, "v3"); }

// ---- the rest: nothing, or a line in the log ----
void Con_Print(const char *s) { Con_Printf("%s", s); }
void VM_Warning(prvm_prog_t *prog, const char *fmt, ...)
{
	char b[1024]; va_list a;
	va_start(a, fmt); vsnprintf(b, sizeof(b), fmt, a); va_end(a);
	Con_Printf("WARNING %s state %s: %s", prog->name, prog->statestring ? prog->statestring : "none", b);
}
void Sys_Print(const char *text, size_t textlen) { }
void Cvar_RegisterVariable(cvar_t *variable) { }
void Host_LockSession(void) { }
void Crypto_LoadKeys(void) { }
static double t_dirtytime;
double Sys_DirtyTime(void) { return t_dirtytime += 0.125; }
int Sys_CheckParm(const char *parm) { return 0; }
void SV_LinkEdict(prvm_edict_t *ent) { Con_Printf("link\n"); }
void SV_FlushBroadcastMessages(void) { }
qbool PRVM_Native_Execute(prvm_prog_t *prog, int fnum, const char *errormessage, const char *vmname) { return false; }
void SV_Savegame_to(prvm_prog_t *prog, const char *name) { Con_Printf("savegame %s\n", name); }
void PRVM_FieldOrder_Apply(prvm_prog_t *prog) { }
void PRVM_FieldOrder_Free(prvm_prog_t *prog) { }
void PRVM_FieldOrder_Init(void) { }
void PRVM_Native_Free(prvm_prog_t *prog) { }
void PRVM_Native_Init(void) { }
void PRVM_Native_Load(prvm_prog_t *prog) { }
host_static_t host; server_t sv; client_state_t cl;
cvar_t csqc_progname = {.string = "csprogs.dat"}, developer, developer_entityparsing, developer_insane;
const char *vm_sv_extensions[1], *vm_m_extensions[1];

// ---- the program's callbacks ----
static jmp_buf t_error;
static void t_raise(const char *format, ...)
{
	char b[4096]; va_list a;
	va_start(a, format); vsnprintf(b, sizeof(b), format, a); va_end(a);
	Con_Printf("ERROR %s\n", b);
	longjmp(t_error, 1);
}
/// numbers by chance, the same in both builds
static unsigned t_random(unsigned n) { t_config.seed = t_config.seed * 1103515245u + 12345u; return (t_config.seed >> 16) % n; }
static void t_prog(prvm_prog_t *prog) { }
static void t_count(prvm_prog_t *prog) { Con_Printf("count\n"); }
static void t_grow(prvm_prog_t *prog) { Con_Printf("grow %i\n", prog->max_edicts); }
static void t_init_edict(prvm_prog_t *prog, prvm_edict_t *ed) { if (t_config.seed) { Con_Printf("init %i\n", PRVM_NUM_FOR_EDICT(ed)); ed->fields.ip[1] = 77; } }
static void t_free_edict(prvm_prog_t *prog, prvm_edict_t *ed) { if (t_config.seed) Con_Printf("free %i\n", PRVM_NUM_FOR_EDICT(ed)); }
static qbool t_load_edict(prvm_prog_t *prog, prvm_edict_t *ed) { return !t_config.seed || t_random(8); }
static void t_execute(prvm_prog_t *prog, func_t f, const char *message)
{
	int self = prog->globaloffsets.self >= 0 ? prog->globals.ip[prog->globaloffsets.self] : 0;
	if (t_config.interpret)
	{
		switch (prog - prvm_prog_list)
		{
		case 0: SVVM_ExecuteProgram(prog, f, message); return;
		case 1: CLVM_ExecuteProgram(prog, f, message); return;
		default: MVM_ExecuteProgram(prog, f, message); return;
		}
	}
	Con_Printf("execute %u %s, self %i, parameter %s\n", f, message, self, PRVM_G_STRING(OFS_PARM0));
	if (!t_config.seed)
		return;
	// the function may remove the entity or make others
	if (!t_random(6) && self > 0 && self < prog->num_edicts) PRVM_ED_Free(prog, prog->edicts + self);
	if (!t_random(6)) Con_Printf("spawned %i\n", PRVM_NUM_FOR_EDICT(PRVM_ED_Alloc(prog)));
}
static void t_required(prvm_prog_t *prog, const char *filename) { }

#define TRY(failed) if (setjmp(t_error)) return failed

// ---- drivers ----
prvm_prog_t *P(prog)(int which) { return &prvm_prog_list[which]; }
void P(settings)(int entityparsing, int insane, int stringdebug, int notify, int follow, const char *noescapes, const char *language, const char *common, const char *own)
{
	developer_entityparsing.integer = entityparsing;
	developer_insane.integer = insane;
	prvm_stringdebug.integer = stringdebug;
	prvm_garbagecollection_notify.integer = notify;
	prvm_leaktest_follow_targetname.integer = follow;
	sv_entfields_noescapes.string = noescapes;
	prvm_language.string = language;
	t_files[0] = common;
	t_files[1] = own;
	prvm_garbagecollection_enable.integer = prvm_garbagecollection_strings.integer = 1;
	prvm_reuseedicts_neverinsameframe.integer = 1;
	prvm_reuseedicts_startuptime.value = 2;
}
void P(gcstrings)(int on) { prvm_garbagecollection_strings.integer = on; }
void P(time)(double t) { host.realtime = t; }
/// an empty program, as SV_/CL_/MP_SetupVM leave it before loading
void P(reset)(int which, qbool leaktest, int max_edicts, int limit_edicts, int reserved)
{
	static const char *names[] = {"server", "client", "menu"};
	prvm_prog_t *prog = &prvm_prog_list[which];
	tpool_t *p = &t_pools[which];
	mempool_t *pool = (mempool_t *)p;
	if (p->head.next)
		_Mem_FreePool(&pool, "", 0);
	p->head.next = p->head.prev = &p->head;
	memset(prog, 0, sizeof(*prog));
	t_dirtytime = 0;
	prog->progs_mempool = (mempool_t *)p;
	prog->name = names[which];
	prog->console_cmd = &t_cmd;
	t_cmd.cvars = &t_cvarstate;
	prog->leaktest_active = leaktest;
	prog->break_statement = -1;
	prog->max_edicts = max_edicts;
	prog->limit_edicts = limit_edicts;
	prog->reserved_edicts = reserved;
	prog->edictprivate_size = which == 0 ? sizeof(edict_engineprivate_t) : 0;
	prog->error_cmd = (void *)t_raise;
	prog->begin_increase_edicts = prog->end_increase_edicts = t_grow;
	prog->init_edict = t_init_edict;
	prog->free_edict = t_free_edict;
	prog->load_edict = t_load_edict;
	prog->init_cmd = prog->reset_cmd = t_prog;
	prog->count_edicts = t_count;
	prog->ExecuteProgram = t_execute;
}
void P(clearcvars)(void) { t_cvarstate.vars = NULL; }
void P(addcvar)(const char *name, const char *value, unsigned flags) { Cvar_Get(&t_cvarstate, name, value, 0, NULL)->flags = flags; }
void P(printcvars)(void)
{
	cvar_t *v;
	for (v = t_cvarstate.vars;v;v = v->next)
		Con_Printf("%s \"%s\" %i %i %i / %i %i %i\n", v->name, v->string, v->globaldefindex[0], v->globaldefindex[1], v->globaldefindex[2], v->globaldefindex_stringno[0], v->globaldefindex_stringno[1], v->globaldefindex_stringno[2]);
}
qbool P(load)(int which, unsigned char *data, size_t size, int numfields, prvm_required_field_t *fields, int numglobals, prvm_required_field_t *globals)
{
	TRY(false);
	PRVM_Prog_Load(&prvm_prog_list[which], "test.dat", data, size, t_required, numfields, fields, numglobals, globals);
	return true;
}
/// only the pool's part of PRVM_Prog_Reset: the leak test and the freeing
void P(leaktest)(int which) { if (!setjmp(t_error)) PRVM_LeakTest(&prvm_prog_list[which]); }

const char *P(getstring)(int which, int num) { return PRVM_GetString(&prvm_prog_list[which], num); }
int P(setenginestring)(int which, const char *s) { TRY(-1); return PRVM_SetEngineString(&prvm_prog_list[which], s); }
const char *P(changeenginestring)(int which, int num, const char *s) { TRY(NULL); return PRVM_ChangeEngineString(&prvm_prog_list[which], num, s); }
int P(settempstring)(int which, const char *s, size_t n) { TRY(-1); return PRVM_SetTempString(&prvm_prog_list[which], s, n); }
int P(allocstring)(int which, size_t size, char **pointer) { TRY(-1); return PRVM_AllocString(&prvm_prog_list[which], size, pointer); }
int P(freestring)(int which, int num) { TRY(-1); PRVM_FreeString(&prvm_prog_list[which], num); return 0; }
void P(gc)(int which, int limit)
{
	prvm_garbagecollection_scan_limit.integer = limit;
	sv.frametime = cl.realframetime = 1;
	PRVM_GarbageCollection(&prvm_prog_list[which]);
}
int P(find)(int which, int kind, const char *name)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	mdef_t *d = NULL; mfunction_t *f; prvm_eval_t *e;
	switch (kind)
	{
	case 0: d = PRVM_ED_FindField(prog, name); return d ? d - prog->fielddefs : -1;
	case 1: d = PRVM_ED_FindGlobal(prog, name); return d ? d - prog->globaldefs : -1;
	case 2: f = PRVM_ED_FindFunction(prog, name); return f ? f - prog->functions : -1;
	default: e = PRVM_ED_FindGlobalEval(prog, name); return e ? (float *)e - prog->globals.fp : -1;
	}
}
#ifdef XRS_RUST
#define PRVM_ED_GlobalAtOfs xrs_progs_globalatofs
#define PRVM_ValueString xrs_progs_valuestring
#endif
int P(atofs)(int which, qbool global, unsigned ofs)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	mdef_t *d = global ? PRVM_ED_GlobalAtOfs(prog, ofs) : PRVM_ED_FieldAtOfs(prog, ofs);
	return d ? d - (global ? prog->globaldefs : prog->fielddefs) : -1;
}
void P(valuestring)(int which, qbool ugly, unsigned type, const void *val, char *line, size_t size)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	if (ugly) PRVM_UglyValueString(prog, type, (prvm_eval_t *)val, line, size);
	else PRVM_ValueString(prog, type, (prvm_eval_t *)val, line, size);
}
int P(parseepair)(int which, int ent, int def, const char *s, qbool backslash)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	TRY(-1);
	return PRVM_ED_ParseEpair(prog, ent < 0 ? NULL : prog->edicts + ent, (ent < 0 ? prog->globaldefs : prog->fielddefs) + def, s, backslash);
}
long P(parseedict)(int which, int ent, const char *data, qbool saveload)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	const char *end;
	TRY(-1);
	end = PRVM_ED_ParseEdict(prog, data, prog->edicts + ent, saveload);
	return end ? end - data : -2;
}
void P(parseglobals)(int which, const char *data) { if (!setjmp(t_error)) PRVM_ED_ParseGlobals(&prvm_prog_list[which], data); }
void P(loadfromfile)(int which, const char *data) { if (!setjmp(t_error)) PRVM_ED_LoadFromFile(&prvm_prog_list[which], data); }
/// entity, or the globals (-1); returns the text
size_t P(write)(int which, int ent, const char **text)
{
	prvm_prog_t *prog = &prvm_prog_list[which];
	t_outlen = 0;
	if (ent < 0) PRVM_ED_WriteGlobals(prog, NULL);
	else PRVM_ED_Write(prog, NULL, prog->edicts + ent);
	*text = t_out;
	return t_outlen;
}
size_t P(output)(const char **text) { size_t n = t_outlen; t_outlen = 0; *text = t_out; return n; }
#ifndef XRS_RUST
void P(po_string)(int parse, char *out, const char *in, size_t size) { if (parse) PRVM_PO_ParseString(out, in, size); else PRVM_PO_UnparseString(out, in, size); }
#endif
