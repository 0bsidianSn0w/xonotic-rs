// memcpyprof.so: LD_PRELOAD shim that counts memcpy calls and bytes per caller (return address), for finding
// who copies when a sampling profile shows memcpy without its caller (memcpy has no frame, so frame-pointer
// unwinding skips its caller). At exit writes MEMCPYPROF_OUT (default memcpyprof.txt): lines
// "<calls> <bytes> <module> <offset>", offsets relative to the module's load base, for addr2line/nm.
// Build: gcc -O2 -fno-builtin -shared -fPIC -o tools/memcpyprof.so tools/memcpyprof.c -ldl
#define _GNU_SOURCE
#include <dlfcn.h>
#include <link.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define SLOTS 65536
static struct { uintptr_t ra; unsigned long long calls, bytes; char mod[96]; uintptr_t off; } tab[SLOTS];
static __thread int busy;

// a plain byte loop: must not call memcpy itself; the compiler is told not to turn it into one
__attribute__((optimize("no-tree-loop-distribute-patterns"))) void *memcpy(void *d, const void *s, size_t n)
{
	uintptr_t ra = (uintptr_t)__builtin_return_address(0);
	size_t h = (ra >> 2) * 0x9E3779B97F4A7C15ull >> 48;
	for (size_t k = 0; k < SLOTS; k++, h = (h + 1) & (SLOTS - 1))
		if (tab[h].ra == ra || !tab[h].ra) {
			if (!tab[h].ra && !busy) {
				// first call from here: name the module now, it may be unloaded before exit
				Dl_info di;
				busy = 1;
				if (dladdr((void *)ra, &di) && di.dli_fname) {
					size_t k2 = 0;
					for (; di.dli_fname[k2] && k2 < sizeof(tab[h].mod) - 1; k2++)
						tab[h].mod[k2] = di.dli_fname[k2];
					tab[h].mod[k2] = 0;
					tab[h].off = ra - (uintptr_t)di.dli_fbase;
				}
				busy = 0;
			}
			tab[h].ra = ra;
			tab[h].calls++;
			tab[h].bytes += n;
			break;
		}
	unsigned char *dp = d;
	const unsigned char *sp = s;
	typedef uint64_t __attribute__((may_alias, aligned(1))) u64u;
	while (n >= 8) { *(u64u *)dp = *(const u64u *)sp; dp += 8; sp += 8; n -= 8; }
	while (n--) *dp++ = *sp++;
	return d;
}

__attribute__((destructor)) static void dump(void)
{
	const char *p = getenv("MEMCPYPROF_OUT");
	FILE *f = fopen(p ? p : "memcpyprof.txt", "w");
	if (!f)
		return;
	for (size_t k = 0; k < SLOTS; k++) {
		if (!tab[k].ra)
			continue;
		if (tab[k].mod[0])
			fprintf(f, "%llu %llu %s %lx\n", tab[k].calls, tab[k].bytes, tab[k].mod, (unsigned long)tab[k].off);
		else
			fprintf(f, "%llu %llu ? %lx\n", tab[k].calls, tab[k].bytes, (unsigned long)tab[k].ra);
	}
	fclose(f);
	// the memory map too, to place callers in anonymous (generated) code
	char mp[4096];
	snprintf(mp, sizeof(mp), "%s.maps", p ? p : "memcpyprof.txt");
	FILE *in = fopen("/proc/self/maps", "r"), *out = fopen(mp, "w");
	if (in && out) {
		char line[1024];
		while (fgets(line, sizeof(line), in))
			fputs(line, out);
	}
	if (in)
		fclose(in);
	if (out)
		fclose(out);
}
