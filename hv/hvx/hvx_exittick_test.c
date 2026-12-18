// SPDX-License-Identifier: GPL-2.0
/*
 * Ticks at the guest's exits (HVX_VM_EXIT_TICK, milestone 476, tentative number). Needs a
 * bare-metal Intel PMU (HVX_VM_PMU_CLOCK).
 *
 * Guest:
 *        movabs $OUTER,%rsi
 *   1:   mov $INNER,%edi
 *   2:   dec %edi ; jnz 2b          -- INNER conditional branches
 *        xor %eax,%eax ; cpuid       -- a retired exit, after j*(INNER+1)-1 branches in round j
 *        dec %rsi ; jnz 1b           -- one more branch
 *        movabs $N2,%rcx
 *   3:   dec %rcx ; jnz 3b           -- N2 branches without an exit
 *        hlt
 *
 *   A. WITHOUT THE FLAG -- every tick lands at its target branch, as before: the same landing
 *                          points, instruction clock and TSC in every run, no overshoot.
 *   B. WITH THE FLAG    -- a tick with target T lands at the first CPUID exit after T (in the
 *                          first part), or at the branch T + HVX_PMU_LATE (in the second part,
 *                          which has no exit). The ticks, those that landed at an exit, and the
 *                          branches past their targets, summed, equal a model of the rule; every
 *                          run gives the same landing points, instruction clock and TSC, with
 *                          no overshoot and far fewer single steps than A.
 *   C. SNAPSHOT         -- with the flag, stop after 1,000 retired events, snapshot, finish;
 *                          restore into the same VM and into a fresh one, finish again: the same
 *                          final values as B.
 * On a module without the flag (HVX_GET_CAPS) only A runs: "PASS (without the flag only)".
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <fcntl.h>
#include <unistd.h>
#include <errno.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include "hvx_abi.h"

#define MEM	(2 * 1024 * 1024)
#define OUTER	100000ULL
#define INNER	1000U
#define N2	20000000ULL
#define P	1000003ULL
#define TOTAL	(OUTER * (INNER + 1) + N2)

struct res {
	uint64_t total, ticks, over, steps, land, icount, tsc, rcx, rsi;
	uint64_t exit_ticks, late_sum;
};

static int vm_open(uint8_t **mem, uint32_t flags)
{
	struct hvx_config cfg;
	int fd = open("/dev/hvx", O_RDWR);
	static const uint8_t code[] = {
		0x48, 0xbe, 0,0,0,0,0,0,0,0,	/*  0: movabs $OUTER,%rsi */
		0xbf, 0,0,0,0,			/* 10: 1: mov $INNER,%edi */
		0xff, 0xcf,			/* 15: 2: dec %edi */
		0x75, 0xfc,			/* 17: jnz 2b */
		0x31, 0xc0,			/* 19: xor %eax,%eax */
		0x0f, 0xa2,			/* 21: cpuid */
		0x48, 0xff, 0xce,		/* 23: dec %rsi */
		0x75, 0xee,			/* 26: jnz 1b (28 - 18 = 10) */
		0x48, 0xb9, 0,0,0,0,0,0,0,0,	/* 28: movabs $N2,%rcx */
		0x48, 0xff, 0xc9,		/* 38: 3: dec %rcx */
		0x75, 0xfb,			/* 41: jnz 3b */
		0xf4,				/* 43: hlt */
	};
	uint64_t outer = OUTER, n2 = N2;
	uint32_t inner = INNER;

	if (fd < 0) { perror("open /dev/hvx"); exit(1); }
	memset(&cfg, 0, sizeof(cfg));
	cfg.mem_size = MEM;
	cfg.flags = HVX_VM_PMU_CLOCK | flags;
	if (ioctl(fd, HVX_CREATE_VM, &cfg) < 0) {
		if (errno == ENODEV) { printf("hvx_exittick_test: SKIP (no usable PMU on this host)\n"); exit(0); }
		perror("HVX_CREATE_VM"); exit(1);
	}
	*mem = mmap(NULL, MEM, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (*mem == MAP_FAILED) { perror("mmap"); exit(1); }
	memcpy(*mem + HVX_GUEST_CODE_BASE, code, sizeof(code));
	memcpy(*mem + HVX_GUEST_CODE_BASE + 2, &outer, 8);
	memcpy(*mem + HVX_GUEST_CODE_BASE + 11, &inner, 4);
	memcpy(*mem + HVX_GUEST_CODE_BASE + 30, &n2, 8);
	return fd;
}

static void start(int fd)
{
	struct hvx_regs r; struct hvx_tsc t; struct hvx_pmu pm;

	memset(&r, 0, sizeof(r)); r.rip = HVX_GUEST_CODE_BASE; r.rsp = MEM - 16; r.rflags = 0x2;
	if (ioctl(fd, HVX_SET_REGS, &r) < 0) { perror("SET_REGS"); exit(1); }
	memset(&t, 0, sizeof(t)); t.tsc = 1000; t.step = 1; t.mode = HVX_TSC_COUNTER;
	if (ioctl(fd, HVX_SET_TSC, &t) < 0) { perror("SET_TSC"); exit(1); }
	memset(&pm, 0, sizeof(pm)); pm.period = P; pm.tick_tsc = 1000000;
	if (ioctl(fd, HVX_SET_PMU, &pm) < 0) { perror("SET_PMU"); exit(1); }
}

static void run(int fd)
{
	struct hvx_exit ex;

	for (;;) {
		memset(&ex, 0, sizeof(ex));
		if (ioctl(fd, HVX_RUN, &ex) < 0) { if (errno == EINTR) continue; perror("HVX_RUN"); exit(1); }
		if (ex.reason == 12)
			return;				/* HLT */
		if (ex.reason == HVX_EXIT_THROTTLE)
			continue;
		fprintf(stderr, "unexpected exit reason %u\n", ex.reason);
		exit(1);
	}
}

static void collect(int fd, struct res *o)
{
	struct hvx_pmu pm;
	struct hvx_snapshot *s = calloc(1, sizeof(*s));
	struct hvx_ftstat *f = calloc(1, sizeof(*f));

	if (ioctl(fd, HVX_GET_PMU, &pm) < 0) { perror("GET_PMU"); exit(1); }
	if (ioctl(fd, HVX_GET_SNAPSHOT, s) < 0) { perror("GET_SNAPSHOT"); exit(1); }
	if (ioctl(fd, HVX_GET_FTSTAT, f) < 0) { perror("GET_FTSTAT"); exit(1); }
	o->total = pm.total; o->ticks = pm.ticks; o->over = pm.overshoots; o->steps = pm.steps;
	o->land = pm.land_hash; o->icount = s->icount; o->tsc = s->tsc;
	o->rcx = s->regs.rcx; o->rsi = s->regs.rsi;
	o->exit_ticks = f->v[0].exit_ticks; o->late_sum = f->v[0].late_sum;
	free(f);
	free(s);
}

static void one(uint32_t flags, struct res *o)
{
	uint8_t *mem;
	int fd = vm_open(&mem, flags);

	start(fd); run(fd); collect(fd, o);
	munmap(mem, MEM); close(fd);
}

/* the rule of HVX_VM_EXIT_TICK, on this guest: the ticks, those at an exit, and the branches
 * past their targets */
static void model(uint64_t *ticks, uint64_t *at_exit, uint64_t *late)
{
	uint64_t t, j;

	*ticks = *at_exit = *late = 0;
	for (t = P; t <= TOTAL; t += P) {
		uint64_t land, hard = t + HVX_PMU_LATE;

		/* the first round whose CPUID comes after the target: j*(INNER+1) - 1 >= t */
		j = (t + 1 + INNER) / (INNER + 1);
		if (j >= 1 && j <= OUTER && j * (INNER + 1) - 1 < hard) {
			land = j * (INNER + 1) - 1;
			(*at_exit)++;
		} else if (hard <= TOTAL) {
			land = hard;
		} else {
			break;			/* the guest halts first */
		}
		(*ticks)++;
		*late += land - t;
	}
}

static void show(const char *what, int i, const struct res *r)
{
	printf("%s run %d: branches=%llu ticks=%llu at_exit=%llu late_sum=%llu overshoots=%llu steps=%llu land=%016llx icount=%llu tsc=%llu\n",
	       what, i, (unsigned long long)r->total, (unsigned long long)r->ticks,
	       (unsigned long long)r->exit_ticks, (unsigned long long)r->late_sum,
	       (unsigned long long)r->over, (unsigned long long)r->steps,
	       (unsigned long long)r->land, (unsigned long long)r->icount,
	       (unsigned long long)r->tsc);
}

static int same(const struct res *a, const struct res *b)
{
	return a->total == b->total && a->ticks == b->ticks && a->land == b->land &&
	       a->icount == b->icount && a->tsc == b->tsc && a->rcx == b->rcx && a->rsi == b->rsi;
}

int main(void)
{
	struct res a[3], b[3], c1, c2, c3;
	struct hvx_caps caps;
	uint64_t mt, mx, ml;
	int i, ok = 1, fd0;

	fd0 = open("/dev/hvx", O_RDWR);
	if (fd0 < 0) { perror("open /dev/hvx"); return 1; }
	memset(&caps, 0, sizeof(caps));
	if (ioctl(fd0, HVX_GET_CAPS, &caps) < 0)
		caps.vm_flags = 0;
	close(fd0);

	for (i = 0; i < 3; i++) {
		one(0, &a[i]);
		show("A", i, &a[i]);
		if (a[i].total != TOTAL || a[i].ticks != TOTAL / P || a[i].over != 0 ||
		    a[i].exit_ticks != 0 || a[i].rcx != 0 || a[i].rsi != 0 || !same(&a[i], &a[0]))
			ok = 0;
	}
	if (!(caps.vm_flags & HVX_VM_EXIT_TICK)) {
		printf(ok ? "hvx_exittick_test: PASS (without the flag only)\n" : "hvx_exittick_test: FAIL\n");
		return ok ? 0 : 1;
	}

	model(&mt, &mx, &ml);
	printf("model: ticks=%llu at_exit=%llu late_sum=%llu (latest landing %llu branches)\n",
	       (unsigned long long)mt, (unsigned long long)mx, (unsigned long long)ml,
	       (unsigned long long)HVX_PMU_LATE);
	for (i = 0; i < 3; i++) {
		one(HVX_VM_EXIT_TICK, &b[i]);
		show("B", i, &b[i]);
		if (b[i].total != TOTAL || b[i].ticks != mt || b[i].exit_ticks != mx ||
		    b[i].late_sum != ml || b[i].over != 0 || b[i].rcx != 0 || b[i].rsi != 0 ||
		    !same(&b[i], &b[0]))
			ok = 0;
		if (b[i].steps * 4 > a[0].steps)
			ok = 0;			/* most ticks land without single steps */
	}
	if (b[0].land == a[0].land)
		ok = 0;				/* the ticks land elsewhere */

	{	/* C: stop after 1,000 retired events, snapshot, finish; restore twice, finish */
		uint8_t *mem, *mem2;
		int fd = vm_open(&mem, HVX_VM_EXIT_TICK), fd2;
		struct hvx_snapshot *s = calloc(1, sizeof(*s));
		uint8_t *save = malloc(MEM);
		struct hvx_run_ctl ctl;

		start(fd);
		memset(&ctl, 0, sizeof(ctl));
		ctl.max_insns = 1000;
		if (ioctl(fd, HVX_RUNC, &ctl) < 0 || ctl.reason != HVX_EXIT_STEP) {
			fprintf(stderr, "C: RUNC did not stop after 1,000 events (reason %u)\n", ctl.reason);
			return 1;
		}
		if (ioctl(fd, HVX_GET_SNAPSHOT, s) < 0) { perror("GET_SNAPSHOT"); return 1; }
		memcpy(save, mem, MEM);
		run(fd); collect(fd, &c1);
		memcpy(mem, save, MEM);
		if (ioctl(fd, HVX_SET_SNAPSHOT, s) < 0) { perror("SET_SNAPSHOT"); return 1; }
		run(fd); collect(fd, &c2);
		fd2 = vm_open(&mem2, HVX_VM_EXIT_TICK);
		start(fd2);
		memcpy(mem2, save, MEM);
		if (ioctl(fd2, HVX_SET_SNAPSHOT, s) < 0) { perror("SET_SNAPSHOT (fresh VM)"); return 1; }
		run(fd2); collect(fd2, &c3);
		printf("C snapshot at branches=%llu | straight: icount=%llu tsc=%llu land=%016llx | restored: icount=%llu tsc=%llu land=%016llx | fresh VM: icount=%llu tsc=%llu land=%016llx\n",
		       (unsigned long long)s->pmu_total,
		       (unsigned long long)c1.icount, (unsigned long long)c1.tsc, (unsigned long long)c1.land,
		       (unsigned long long)c2.icount, (unsigned long long)c2.tsc, (unsigned long long)c2.land,
		       (unsigned long long)c3.icount, (unsigned long long)c3.tsc, (unsigned long long)c3.land);
		if (c1.total != TOTAL || c1.icount != b[0].icount || c1.tsc != b[0].tsc ||
		    c1.land != b[0].land || c2.icount != c1.icount || c2.tsc != c1.tsc ||
		    c3.icount != c1.icount || c3.tsc != c1.tsc || c3.total != TOTAL)
			ok = 0;
		munmap(mem2, MEM); close(fd2);
		munmap(mem, MEM); close(fd);
		free(save);
		free(s);
	}
	printf(ok ? "hvx_exittick_test: PASS (ticks at the guest's exits or at the latest branch, the model's sums, snapshot-safe)\n"
		  : "hvx_exittick_test: FAIL\n");
	return ok ? 0 : 1;
}
