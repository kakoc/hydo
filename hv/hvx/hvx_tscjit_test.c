// SPDX-License-Identifier: GPL-2.0
/*
 * hvx_tscjit_test - the seeded TSC reads of HVX_VM_TSC_JITTER (milestone 454).
 *
 * The guest reads the TSC 1024 times in a loop and stores every value, with a HLT after the
 * 512th read. The test checks:
 *   1. HVX_GET_CAPS lists HVX_VM_TSC_JITTER;
 *   2. a VM without the flag reads exactly as before: every difference is the step;
 *   3. a VM with the flag reads base + the step per read + the seeded amounts of hvx_abi.h, value
 *      for value (the model below), so the values rise strictly;
 *   4. the differences pass the start-up health tests of Go's FIPS entropy source on their low
 *      byte (no run of 41 equal values, no value 410 times in 512) and the stuck test of the
 *      CPU jitter source of AWS-LC (a difference, or its first or second derivative, of 0) at
 *      fewer than one in ten;
 *   5. a second VM with the flag reads the same values, and a snapshot taken at the HLT and
 *      restored reads the same second half again;
 * and prints the FNV-1a hash of the 1024 values of the VM with the flag.
 * A module without the flag (older than milestone 454) prints SKIP and exits 0.
 *
 * Build:  cc -O2 -Wall -o hvx_tscjit_test hvx_tscjit_test.c
 * Run:    sudo ./hvx_tscjit_test   (a side module through race/devshim.c and HVX_DEV)
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <inttypes.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>

#include "hvx_abi.h"

#define EXIT_HLT	12
#define GUEST_MEM_BYTES	(64UL * 4096)
#define RESULT_GPA	0x8000UL
#define N_READS		1024
#define TSC_SEED	0x0000000100000000ULL
#define TSC_STEP	1600ULL			/* hydo's step with the guest's TSC clock */

/*
 * Guest code at HVX_GUEST_CODE_BASE (0x3000):
 *   movabs $0x8000, %rbx
 *   mov    $1024, %ecx
 * loop:
 *   rdtsc
 *   mov    %eax, (%rbx)
 *   mov    %edx, 4(%rbx)
 *   add    $8, %rbx
 *   cmp    $513, %ecx
 *   jne    1f
 *   hlt                      ; after the 512th read: the snapshot point
 * 1:
 *   dec    %ecx
 *   jnz    loop
 *   hlt
 */
static const unsigned char guest_code[] = {
	0x48, 0xbb, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,	/* movabs $0x8000,%rbx */
	0xb9, 0x00, 0x04, 0x00, 0x00,					/* mov $1024,%ecx */
	/* loop (offset 15) */
	0x0f, 0x31,							/* rdtsc */
	0x89, 0x03,							/* mov %eax,(%rbx) */
	0x89, 0x53, 0x04,						/* mov %edx,4(%rbx) */
	0x48, 0x83, 0xc3, 0x08,						/* add $8,%rbx */
	0x81, 0xf9, 0x01, 0x02, 0x00, 0x00,				/* cmp $513,%ecx */
	0x75, 0x01,							/* jne +1 */
	0xf4,								/* hlt */
	0xff, 0xc9,							/* dec %ecx */
	0x75, 0xe8,							/* jnz loop */
	0xf4,								/* hlt */
};
#define FIRST_HLT_OFF	34	/* offset of the HLT after the 512th read */
#define LAST_HLT_OFF	39

static uint64_t mix(uint64_t x)	/* splitmix64, the module's fault_mix */
{
	x += 0x9e3779b97f4a7c15ULL;
	x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9ULL;
	x = (x ^ (x >> 27)) * 0x94d049bb133111ebULL;
	return x ^ (x >> 31);
}

static int mkvm(int jitter, void **mem)
{
	struct hvx_config cfg = { .mem_size = GUEST_MEM_BYTES, .flags = jitter ? HVX_VM_TSC_JITTER : 0 };
	struct hvx_tsc tsc = { .tsc = TSC_SEED, .step = TSC_STEP, .mode = HVX_TSC_COUNTER };
	struct hvx_regs regs;
	int fd = open("/dev/hvx", O_RDWR);

	if (fd < 0) { perror("open /dev/hvx"); return -1; }
	if (ioctl(fd, HVX_CREATE_VM, &cfg) < 0) { perror("HVX_CREATE_VM"); close(fd); return -1; }
	*mem = mmap(NULL, GUEST_MEM_BYTES, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (*mem == MAP_FAILED) { perror("mmap"); close(fd); return -1; }
	memcpy((unsigned char *)*mem + HVX_GUEST_CODE_BASE, guest_code, sizeof(guest_code));
	if (ioctl(fd, HVX_SET_TSC, &tsc) < 0) { perror("HVX_SET_TSC"); close(fd); return -1; }
	memset(&regs, 0, sizeof(regs));
	regs.rip = HVX_GUEST_CODE_BASE;
	regs.rsp = GUEST_MEM_BYTES - 16;
	regs.rflags = 0x2;
	if (ioctl(fd, HVX_SET_REGS, &regs) < 0) { perror("HVX_SET_REGS"); close(fd); return -1; }
	return fd;
}

/* run to the next HLT, which must be at `off`, and step over it */
static int run_to_hlt(int fd, unsigned off)
{
	struct hvx_exit ex;
	struct hvx_regs regs;

	if (ioctl(fd, HVX_RUN, &ex) < 0) { perror("HVX_RUN"); return -1; }
	if (ex.reason != EXIT_HLT) {
		fprintf(stderr, "hvx_tscjit_test: exit %u, expected HLT\n", ex.reason);
		return -1;
	}
	if (ioctl(fd, HVX_GET_REGS, &regs) < 0) { perror("HVX_GET_REGS"); return -1; }
	if (regs.rip != HVX_GUEST_CODE_BASE + off && regs.rip != HVX_GUEST_CODE_BASE + off + 1) {
		fprintf(stderr, "hvx_tscjit_test: HLT at 0x%" PRIx64 ", expected offset %u\n",
			(uint64_t)regs.rip, off);
		return -1;
	}
	regs.rip = HVX_GUEST_CODE_BASE + off + 1;
	return ioctl(fd, HVX_SET_REGS, &regs) < 0 ? -1 : 0;
}

static void readout(void *mem, uint64_t *v)
{
	memcpy(v, (unsigned char *)mem + RESULT_GPA, N_READS * 8);
}

int main(void)
{
	static uint64_t a[N_READS], b[N_READS], c[N_READS];
	static struct hvx_snapshot snap;
	struct hvx_caps caps;
	void *ma, *mb;
	int fa, fb, i, fails = 0, run = 1, stuck = 0, distinct = 0;
	int counts[256] = { 0 };
	unsigned char seen[1024] = { 0 };
	uint64_t h = 0xcbf29ce484222325ULL, t, d, d1 = 0, d2 = 0;
	unsigned char x[N_READS - 1];

	fa = open("/dev/hvx", O_RDWR);
	if (fa < 0) { perror("open /dev/hvx"); return 1; }
	memset(&caps, 0, sizeof(caps));
	if (ioctl(fa, HVX_GET_CAPS, &caps) < 0 || !(caps.vm_flags & HVX_VM_TSC_JITTER)) {
		printf("hvx_tscjit_test: SKIP: this module has no HVX_VM_TSC_JITTER (older than milestone 454)\n");
		close(fa);
		return 0;
	}
	close(fa);

	/* 2. without the flag: every difference is the step */
	if ((fa = mkvm(0, &ma)) < 0 || run_to_hlt(fa, FIRST_HLT_OFF) || run_to_hlt(fa, LAST_HLT_OFF))
		return 1;
	readout(ma, a);
	close(fa);
	for (i = 0; i < N_READS; i++)
		if (a[i] != TSC_SEED + (uint64_t)i * TSC_STEP)
			fails++;
	printf("hvx_tscjit_test: without the flag: %d of %d reads off the step\n", fails, N_READS);
	if (fails)
		return 1;

	/* 3. with the flag: the model, value for value */
	if ((fa = mkvm(1, &ma)) < 0 || run_to_hlt(fa, FIRST_HLT_OFF))
		return 1;
	if (ioctl(fa, HVX_GET_SNAPSHOT, &snap) < 0) { perror("HVX_GET_SNAPSHOT"); return 1; }
	if (run_to_hlt(fa, LAST_HLT_OFF))
		return 1;
	readout(ma, a);
	t = TSC_SEED;
	for (i = 0; i < N_READS; i++) {
		t += mix(HVX_TSC_JITTER_KEY ^ (uint64_t)i) & HVX_TSC_JITTER_MASK;	/* vCPU 0 */
		if (a[i] != t)
			fails++;
		t += TSC_STEP;
		h = (h ^ a[i]) * 0x100000001b3ULL;
	}
	printf("hvx_tscjit_test: with the flag: %d of %d reads off the model; first %" PRIu64
	       " last %" PRIu64 "\n", fails, N_READS, (uint64_t)(a[0] - TSC_SEED), (uint64_t)(a[N_READS - 1] - TSC_SEED));
	if (fails)
		return 1;

	/* 4. the health tests on the differences */
	for (i = 1; i < N_READS; i++) {
		d = a[i] - a[i - 1];
		if (d <= TSC_STEP - 1 || d > TSC_STEP + HVX_TSC_JITTER_MASK) {
			printf("hvx_tscjit_test: FAIL: difference %" PRIu64 " at read %d\n", d, i);
			return 1;
		}
		x[i - 1] = (unsigned char)d;
		if (!seen[d - TSC_STEP]) { seen[d - TSC_STEP] = 1; distinct++; }
		if (i >= 3 && (!d || d == d1 || d - d1 == d1 - d2))
			stuck++;
		d2 = d1;
		d1 = d;
	}
	for (i = 1; i < N_READS - 1; i++) {
		run = x[i] == x[i - 1] ? run + 1 : 1;
		if (run >= 41) { printf("hvx_tscjit_test: FAIL: repetition count test\n"); return 1; }
	}
	for (i = 0; i < N_READS - 1; i++) {
		counts[x[i]]++;
		if (i >= 512)
			counts[x[i - 512]]--;
		if (counts[x[i]] >= 410) { printf("hvx_tscjit_test: FAIL: adaptive proportion test\n"); return 1; }
	}
	printf("hvx_tscjit_test: %d distinct differences, %d stuck of %d\n", distinct, stuck, N_READS - 3);
	if (stuck * 10 >= N_READS - 3)
		return 1;

	/* 5. a second VM, and the snapshot restored */
	if ((fb = mkvm(1, &mb)) < 0 || run_to_hlt(fb, FIRST_HLT_OFF) || run_to_hlt(fb, LAST_HLT_OFF))
		return 1;
	readout(mb, b);
	close(fb);
	if (memcmp(a, b, sizeof(a))) { printf("hvx_tscjit_test: FAIL: a second VM read other values\n"); return 1; }
	memset((unsigned char *)ma + RESULT_GPA + 512 * 8, 0, 512 * 8);
	if (ioctl(fa, HVX_SET_SNAPSHOT, &snap) < 0) { perror("HVX_SET_SNAPSHOT"); return 1; }
	{
		struct hvx_regs regs;

		/* the snapshot holds the RIP at the first HLT: step over it again */
		if (ioctl(fa, HVX_GET_REGS, &regs) < 0) { perror("HVX_GET_REGS"); return 1; }
		regs.rip = HVX_GUEST_CODE_BASE + FIRST_HLT_OFF + 1;
		if (ioctl(fa, HVX_SET_REGS, &regs) < 0) { perror("HVX_SET_REGS"); return 1; }
	}
	if (run_to_hlt(fa, LAST_HLT_OFF))
		return 1;
	readout(ma, c);
	close(fa);
	if (memcmp(a, c, sizeof(a))) { printf("hvx_tscjit_test: FAIL: the restored snapshot read other values\n"); return 1; }

	printf("hvx_tscjit_test: PASS: seeded reads match the model, pass the health tests, and "
	       "repeat in a second VM and from a snapshot; fp %016" PRIx64 "\n", h);
	return 0;
}
