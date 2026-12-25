// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// what glstate_harness.c offers to glstate_driver.c
#include <setjmp.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#define GLSTATE_DATASIZE (1 << 20)

typedef struct
{
	const char *what;
	int op;
	uint64_t fields[10];
}
event_t;

/// what doesn't work
typedef struct
{
	int storage, map, create, compile, fence, framebuffer, write;
	int defaultfbo;
}
glstate_fail_t;
extern glstate_fail_t glstate_fail;

extern jmp_buf glstate_jmp;
extern unsigned char glstate_data[GLSTATE_DATASIZE];
extern unsigned int glstate_palette[2][256];
uint64_t glstate_hash(uint64_t h, const void *data, size_t size);
uint64_t glstate_hashf(uint64_t h, const float *f, int n);
void glstate_log(const char *what, uint64_t value);
unsigned int glstate_rnd(unsigned int n);
void glstate_op(int op);
void glstate_newcontext(void);
void glstate_enter(int side, uint64_t seed);
void glstate_logcontext(void);
void glstate_setfile(const unsigned char *data, int size);
int glstate_live(void);
void glstate_optional(int have);
