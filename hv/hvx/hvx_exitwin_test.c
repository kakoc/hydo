// SPDX-License-Identifier: GPL-2.0
/*
 * The exit window (HVX_VM_EXIT_WINDOW, milestone 491, tentative number): the module records the
 * guest's last events and counts them, and changes nothing else.
 *
 * Guest (interrupts off throughout):
 *        mov $0x832,%ecx ; mov $0x40,%eax ; xor %edx,%edx ; wrmsr   -- LVT timer: vector 0x40
 *        mov $0x6e0,%ecx ; mov $DEADLINE,%eax ; wrmsr               -- IA32_TSC_DEADLINE
 *        mov $N,%esi
 *   1:   xor %eax,%eax ; cpuid ; rdtsc ; dec %esi ; jnz 1b          -- 2N retired exits
 *        movabs $N2,%rcx
 *   3:   dec %rcx ; jnz 3b                                          -- N2 branches, no exit
 *        hlt
 * The deadline passes inside the first loop; with interrupts off the timer's interrupt stays
 * posted and is never injected, so every later event has it due (the starved timer the host's
 * account calls stuck).
 *
 *   A. WITHOUT THE FLAG -- the final state; HVX_GET_EXIT_WINDOW answers EINVAL.
 *   B. WITH THE FLAG    -- the same final state as A, twice. The counters: N CPUID and N RDTSC
 *                          exits in the histogram, 2 WRMSR, 1 HLT, events = 2N + 3 + ticks, no
 *                          interrupt injected, no event in user mode, the timer due at the HLT and
 *                          not at the first WRMSR. The ring: the newest HVX_EXITWIN_N entries, the
 *                          last the HLT at its address, the virtual TSC never going back; `since`
 *                          and `ents` 0 copy what hvx_abi.h says.
 * Both run without the PMU clock; when the host has an exact PMU (A repeats with it), the same
 * guest runs with the clock too, and B's ticks equal HVX_GET_PMU's.
 *
 * `hvx_exitwin_test quick` (the debug kernel's bundle, where every exit of a nested VM is slow)
 * runs A and B once each instead of twice, and leaves out the part with the PMU clock (the bare-
 * metal suite runs it); B is still compared with A. Each line gives the seconds of its run.
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <fcntl.h>
#include <unistd.h>
#include <time.h>
#include <errno.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include "hvx_abi.h"

#define MEM		(2 * 1024 * 1024)
#define N		40000U		/* 2N + 3 events: more than the ring holds */
#define N2		5000000ULL
#define DEADLINE	51000U
#define HLT_AT		56
#define P		1000003ULL

struct res {
	uint64_t icount, tsc, rip, rsi, rcx, pmu_total, pmu_ticks, pmu_land;
};

static int vm_open(uint8_t **mem, uint32_t flags)
{
	struct hvx_config cfg;
	int fd = open("/dev/hvx", O_RDWR);
	static const uint8_t code[] = {
		0xb9, 0x32, 0x08, 0x00, 0x00,	/*  0: mov $0x832,%ecx */
		0xb8, 0x40, 0x00, 0x00, 0x00,	/*  5: mov $0x40,%eax */
		0x31, 0xd2,			/* 10: xor %edx,%edx */
		0x0f, 0x30,			/* 12: wrmsr */
		0xb9, 0xe0, 0x06, 0x00, 0x00,	/* 14: mov $0x6e0,%ecx */
		0xb8, 0,0,0,0,			/* 19: mov $DEADLINE,%eax */
		0x0f, 0x30,			/* 24: wrmsr */
		0xbe, 0,0,0,0,			/* 26: mov $N,%esi */
		0x31, 0xc0,			/* 31: 1: xor %eax,%eax */
		0x0f, 0xa2,			/* 33: cpuid */
		0x0f, 0x31,			/* 35: rdtsc */
		0xff, 0xce,			/* 37: dec %esi */
		0x75, 0xf6,			/* 39: jnz 1b */
		0x48, 0xb9, 0,0,0,0,0,0,0,0,	/* 41: movabs $N2,%rcx */
		0x48, 0xff, 0xc9,		/* 51: 3: dec %rcx */
		0x75, 0xfb,			/* 54: jnz 3b */
		0xf4,				/* 56: hlt */
	};
	uint32_t dl = DEADLINE, n = N;
	uint64_t n2 = N2;

	if (fd < 0) { perror("open /dev/hvx"); exit(1); }
	memset(&cfg, 0, sizeof(cfg));
	cfg.mem_size = MEM;
	cfg.flags = flags;
	if (ioctl(fd, HVX_CREATE_VM, &cfg) < 0) {
		close(fd);
		return -errno;
	}
	*mem = mmap(NULL, MEM, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (*mem == MAP_FAILED) { perror("mmap"); exit(1); }
	memcpy(*mem + HVX_GUEST_CODE_BASE, code, sizeof(code));
	memcpy(*mem + HVX_GUEST_CODE_BASE + 20, &dl, 4);
	memcpy(*mem + HVX_GUEST_CODE_BASE + 27, &n, 4);
	memcpy(*mem + HVX_GUEST_CODE_BASE + 43, &n2, 8);
	return fd;
}

static void start(int fd, int pmu)
{
	struct hvx_regs r; struct hvx_tsc t; struct hvx_pmu pm;

	memset(&r, 0, sizeof(r)); r.rip = HVX_GUEST_CODE_BASE; r.rsp = MEM - 16; r.rflags = 0x2;
	if (ioctl(fd, HVX_SET_REGS, &r) < 0) { perror("SET_REGS"); exit(1); }
	memset(&t, 0, sizeof(t)); t.tsc = 1000; t.step = 1; t.mode = HVX_TSC_COUNTER;
	if (ioctl(fd, HVX_SET_TSC, &t) < 0) { perror("SET_TSC"); exit(1); }
	if (pmu) {
		memset(&pm, 0, sizeof(pm)); pm.period = P; pm.tick_tsc = 1;
		if (ioctl(fd, HVX_SET_PMU, &pm) < 0) { perror("SET_PMU"); exit(1); }
	}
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

static void collect(int fd, int pmu, struct res *o)
{
	struct hvx_snapshot *s = calloc(1, sizeof(*s));
	struct hvx_pmu pm;

	if (ioctl(fd, HVX_GET_SNAPSHOT, s) < 0) { perror("GET_SNAPSHOT"); exit(1); }
	memset(o, 0, sizeof(*o));
	o->icount = s->icount; o->tsc = s->tsc; o->rip = s->regs.rip;
	o->rsi = s->regs.rsi; o->rcx = s->regs.rcx;
	if (pmu) {
		if (ioctl(fd, HVX_GET_PMU, &pm) < 0) { perror("GET_PMU"); exit(1); }
		o->pmu_total = pm.total; o->pmu_ticks = pm.ticks; o->pmu_land = pm.land_hash;
	}
	free(s);
}

static int same(const struct res *a, const struct res *b)
{
	return !memcmp(a, b, sizeof(*a));
}

static void show(const char *what, int i, const struct res *r)
{
	printf("%s run %d: icount=%llu tsc=%llu rip=%#llx branches=%llu ticks=%llu land=%016llx\n",
	       what, i, (unsigned long long)r->icount, (unsigned long long)r->tsc,
	       (unsigned long long)r->rip, (unsigned long long)r->pmu_total,
	       (unsigned long long)r->pmu_ticks, (unsigned long long)r->pmu_land);
}

/* A: the final state without the flag (and EINVAL for the window); 1 when the VM was made */
static int plain(int pmu, struct res *o)
{
	uint8_t *mem;
	int fd = vm_open(&mem, pmu ? HVX_VM_PMU_CLOCK : 0);
	struct hvx_exitwin w;

	if (fd < 0)
		return 0;
	start(fd, pmu); run(fd); collect(fd, pmu, o);
	memset(&w, 0, sizeof(w));
	/* EINVAL without the flag; ENOTTY from a module that lacks the ioctl */
	if (ioctl(fd, HVX_GET_EXIT_WINDOW, &w) == 0 || (errno != EINVAL && errno != ENOTTY)) {
		printf("A: HVX_GET_EXIT_WINDOW without the flag did not answer EINVAL\n");
		exit(1);
	}
	munmap(mem, MEM); close(fd);
	return 1;
}

/* B: the run with the flag, its window, and the checks of its counters and ring */
static int window(int pmu, struct res *o, struct hvx_exitwin *keep)
{
	uint8_t *mem;
	int fd = vm_open(&mem, HVX_VM_EXIT_WINDOW | (pmu ? HVX_VM_PMU_CLOCK : 0));
	struct hvx_exitwin w;
	struct hvx_exitwin_ent *e = calloc(HVX_EXITWIN_N, sizeof(*e));
	uint64_t want, i;
	const struct hvx_exitwin_ent *last;
	int ok = 1;

	if (fd < 0) { printf("B: HVX_CREATE_VM with the flag: %s\n", strerror(-fd)); exit(1); }
	start(fd, pmu); run(fd); collect(fd, pmu, o);
	memset(&w, 0, sizeof(w));
	w.ents = (uintptr_t)e;
	w.n = HVX_EXITWIN_N;
	if (ioctl(fd, HVX_GET_EXIT_WINDOW, &w) < 0) { perror("GET_EXIT_WINDOW"); exit(1); }
	want = 2ULL * N + 3 + w.ticks;
	last = &e[w.n - 1];
	printf("B%s: events=%llu ticks=%llu irqs=%llu timer_irqs=%llu hlt=%llu timer_due=%llu user=%llu tsc=%llu cpuid=%llu rdtsc=%llu wrmsr=%llu copied=%u last: reason=%u rip=%#llx due=%u\n",
	       pmu ? " (PMU clock)" : "",
	       (unsigned long long)w.events, (unsigned long long)w.ticks,
	       (unsigned long long)w.irqs, (unsigned long long)w.timer_irqs,
	       (unsigned long long)w.hlt, (unsigned long long)w.timer_due,
	       (unsigned long long)w.user, (unsigned long long)w.tsc,
	       (unsigned long long)w.hist[10], (unsigned long long)w.hist[16],
	       (unsigned long long)w.hist[32], w.n, HVX_EXITWIN_REASON(last->info),
	       (unsigned long long)last->rip, !!(last->info & HVX_EXITWIN_DUE));
	if (w.events != want || w.hist[10] != N || w.hist[16] != N || w.hist[32] != 2 ||
	    w.hlt != 1 || w.irqs != 0 || w.timer_irqs != 0 || w.user != 0 || w.cap != HVX_EXITWIN_N ||
	    w.n != HVX_EXITWIN_N || w.timer_due == 0 || w.timer_due >= w.events ||
	    w.tsc != last->tsc || w.reserved[0] || w.reserved[3])
		ok = 0;
	if (pmu ? w.ticks != o->pmu_ticks : w.ticks != 0)
		ok = 0;
	if (HVX_EXITWIN_REASON(last->info) != 12 || last->rip != HVX_GUEST_CODE_BASE + HLT_AT ||
	    !(last->info & HVX_EXITWIN_DUE) || HVX_EXITWIN_CPL(last->info) != 0 ||
	    HVX_EXITWIN_VCPU(last->info) != 0)
		ok = 0;
	for (i = 1; i < w.n; i++)
		if (e[i].tsc < e[i - 1].tsc)
			ok = 0;
	if (!ok)
		printf("B: the counters or the ring are not what the guest did\n");
	*keep = w;
	keep->ents = 0;			/* a pointer of this run: not compared */
	keep->hist[1] = keep->hist[52] = 0;	/* the host's interrupts and timer: not the guest's */
	keep->hist[0] = 0;		/* exceptions or NMIs: a host NMI exits too */
	keep->hist[37] = 0;		/* landing steps: their count follows the PMU's skid */

	/* the first WRMSR is the first event: no timer was armed */
	memset(&w, 0, sizeof(w));
	w.ents = (uintptr_t)e; w.n = 1; w.since = 0;
	memset(e, 0xff, sizeof(*e));
	if (ioctl(fd, HVX_GET_EXIT_WINDOW, &w) < 0 || w.n != 1 || e[0].rip != last->rip)
		ok = 0;				/* n = 1: the newest one, the HLT */
	/* since: the newest 10; ents 0: none */
	memset(&w, 0, sizeof(w));
	w.ents = (uintptr_t)e; w.n = HVX_EXITWIN_N; w.since = keep->events - 10;
	if (ioctl(fd, HVX_GET_EXIT_WINDOW, &w) < 0 || w.n != 10 ||
	    HVX_EXITWIN_REASON(e[9].info) != 12)
		ok = 0;
	memset(&w, 0, sizeof(w));
	w.n = HVX_EXITWIN_N; w.since = 0;
	if (ioctl(fd, HVX_GET_EXIT_WINDOW, &w) < 0 || w.n != 0 || w.events != keep->events)
		ok = 0;
	if (!ok)
		printf("B: since, n or ents 0 copied the wrong entries\n");
	munmap(mem, MEM); close(fd);

	/* a VM whose only events are the two WRMSRs and the HLT: the first has no timer due */
	{
		uint8_t *m2;
		int f2 = vm_open(&m2, HVX_VM_EXIT_WINDOW);
		uint32_t one = 1;

		/* one round, a deadline that has passed (so the HLT is not an idle wait for it), and
		 * nops for the second loop */
		memcpy(m2 + HVX_GUEST_CODE_BASE + 20, &one, 4);
		memcpy(m2 + HVX_GUEST_CODE_BASE + 27, &one, 4);
		memset(m2 + HVX_GUEST_CODE_BASE + 41, 0x90, HLT_AT - 41);
		start(f2, 0); run(f2);
		memset(&w, 0, sizeof(w));
		w.ents = (uintptr_t)e; w.n = HVX_EXITWIN_N;
		if (ioctl(f2, HVX_GET_EXIT_WINDOW, &w) < 0 || w.events != 5 || w.n != 5 ||
		    HVX_EXITWIN_REASON(e[0].info) != 32 || (e[0].info & HVX_EXITWIN_DUE) ||
		    e[0].aux != 0x832 || e[1].aux != 0x6e0 || e[0].rip != HVX_GUEST_CODE_BASE + 12 ||
		    HVX_EXITWIN_REASON(e[4].info) != 12) {
			printf("B: the short guest's events are wrong (events=%llu)\n",
			       (unsigned long long)w.events);
			ok = 0;
		}
		munmap(m2, MEM); close(f2);
	}
	free(e);
	return ok;
}

static double secs(void)
{
	struct timespec t;

	clock_gettime(CLOCK_MONOTONIC, &t);
	return t.tv_sec + t.tv_nsec / 1e9;
}

int main(int argc, char **argv)
{
	struct res a[2], b[2], pa[2], pb[2];
	struct hvx_exitwin w[2], pw[2];
	struct hvx_caps caps;
	int i, ok = 1, fd0, pmu;
	const int quick = argc > 1 && !strcmp(argv[1], "quick"), reps = quick ? 1 : 2;
	double t;

	fd0 = open("/dev/hvx", O_RDWR);
	if (fd0 < 0) { perror("open /dev/hvx"); return 1; }
	memset(&caps, 0, sizeof(caps));
	if (ioctl(fd0, HVX_GET_CAPS, &caps) < 0)
		caps.vm_flags = 0;
	close(fd0);

	for (i = 0; i < reps; i++) {
		t = secs();
		plain(0, &a[i]);
		printf("(%.2f s) ", secs() - t);
		show("A", i, &a[i]);
		if (!same(&a[i], &a[0]) || a[i].rsi || a[i].rcx)
			ok = 0;
	}
	if (!(caps.vm_flags & HVX_VM_EXIT_WINDOW)) {
		printf(ok ? "hvx_exitwin_test: PASS (without the flag only)\n" : "hvx_exitwin_test: FAIL\n");
		return ok ? 0 : 1;
	}
	for (i = 0; i < reps; i++) {
		t = secs();
		ok &= window(0, &b[i], &w[i]);
		printf("(%.2f s) ", secs() - t);
		show("B", i, &b[i]);
		if (!same(&b[i], &a[0]) || memcmp(&w[i], &w[0], sizeof(w[0]))) {
			printf("B run %d: another final state or window than run 0 or A\n", i);
			ok = 0;
		}
	}

	pmu = !quick && plain(1, &pa[0]) && plain(1, &pa[1]);
	if (quick) {
		printf("quick: the part with the PMU clock is left out\n");
	} else if (pmu && same(&pa[0], &pa[1]) && pa[0].pmu_total) {
		show("A (PMU clock)", 0, &pa[0]);
		for (i = 0; i < 2; i++) {
			ok &= window(1, &pb[i], &pw[i]);
			show("B (PMU clock)", i, &pb[i]);
			if (!same(&pb[i], &pa[0]) || memcmp(&pw[i], &pw[0], sizeof(pw[0])) ||
			    pw[i].ticks == 0) {
				printf("B (PMU clock) run %d: another final state or window\n", i);
				ok = 0;
			}
		}
	} else {
		printf("the PMU clock is %s here: its part is skipped\n", pmu ? "not exact" : "not usable");
	}
	printf(ok ? "hvx_exitwin_test: PASS (the same guest with and without the window, its counters and ring)\n"
		  : "hvx_exitwin_test: FAIL\n");
	return ok ? 0 : 1;
}
