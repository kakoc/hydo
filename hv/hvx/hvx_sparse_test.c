// SPDX-License-Identifier: GPL-2.0
/*
 * hvx_sparse_test - the sparse disk image of milestone 451 (HVX_DISK_SPARSE, HVX_GET_DISK_MAP).
 *
 * Without a guest, through the ioctls and the disk mmap window. It checks:
 *   1. HVX_GET_CAPS lists HVX_DISK_SPARSE in disk_flags and says 32768 MiB in disk_max_mib;
 *   2. a full image above 4 GiB is refused (EINVAL), as before, and so is a sparse one above
 *      32 GiB;
 *   3. a sparse image of 16 GiB takes no page at HVX_SET_DISK: HVX_GET_DISK_MAP says 0 present;
 *   4. a write through the disk window gives memory to the pages written and to no other
 *      (three pages: at 0, past 5 GiB and the last), and the bytes read back;
 *   5. HVX_GET_DISK reads a page that was never written as zero and leaves it without memory;
 *   6. HVX_SET_DISK of the same size with data writes the bytes (and only then gives memory);
 *      a new size makes a new, empty image;
 *   7. a full image of 1 MiB has every page present (the map of an image without the flag).
 * A module without the flag (older than milestone 451) refuses it: the test prints SKIP and
 * passes, so the regression suite can run it against the shared module before its reload.
 *
 * Build: cc -O2 -Wall -o hvx_sparse_test hvx_sparse_test.c
 * Run:   sudo ./hvx_sparse_test     (through ~/bin/hvx-run on the bare-metal machine)
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <inttypes.h>
#include <errno.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>

#include "hvx_abi.h"

/* a header older than milestone 451 (the loaded module's, on the bare-metal machine) */
#ifndef HVX_DISK_SPARSE
#define HVX_DISK_SPARSE		(1ULL << 1)
#define HVX_DISK_MAX_SPARSE	(32UL << 30)
struct hvx_disk_map {
	__u64 bitmap;
	__u64 n_pages;
	__u64 present;
};
#define HVX_GET_DISK_MAP _IOWR(HVX_IOC_MAGIC, 71, struct hvx_disk_map)
struct hvx_caps51 {
	__u32 vm_flags;
	__u32 disk_flags;
	__u32 disk_max_mib;
	__u32 reserved[5];
};
#define CAPS_T struct hvx_caps51
#ifndef HVX_GET_CAPS
#define HVX_GET_CAPS	_IOR(HVX_IOC_MAGIC, 70, struct hvx_caps51)
#endif
#else
#define CAPS_T struct hvx_caps
#endif

#define GUEST_MEM_BYTES	(64UL * 4096)
#define BIG		(16ULL << 30)
#define PG		4096ULL

static int fails;
#define CHECK(c, ...) do { if (c) { printf("  ok   " __VA_ARGS__); printf("\n"); } \
	else { printf("  FAIL " __VA_ARGS__); printf("\n"); fails++; } } while (0)

static int64_t present(int fd, uint64_t npages, uint64_t *bits)
{
	struct hvx_disk_map m = { .bitmap = (uint64_t)(uintptr_t)bits, .n_pages = npages };

	if (ioctl(fd, HVX_GET_DISK_MAP, &m) < 0)
		return -errno;
	return (int64_t)m.present;
}

static int bit(const uint64_t *bits, uint64_t pg)
{
	return (bits[pg / 64] >> (pg % 64)) & 1;
}

int main(void)
{
	const char *dev = getenv("HVX_DEV") ? getenv("HVX_DEV") : "/dev/hvx";
	CAPS_T caps;
	struct hvx_config cfg = { .mem_size = GUEST_MEM_BYTES };
	struct hvx_disk dk;
	uint64_t npages = BIG / PG, *bits;
	uint8_t *disk, *buf;
	int fd;

	fd = open(dev, O_RDWR);
	if (fd < 0) { perror(dev); return 1; }
	memset(&caps, 0, sizeof(caps));
	if (ioctl(fd, HVX_GET_CAPS, &caps) < 0 || !(caps.disk_flags & HVX_DISK_SPARSE)) {
		printf("hvx_sparse_test: SKIP: this module has no HVX_DISK_SPARSE (older than milestone 451)\n");
		return 0;
	}
	printf("hvx_sparse_test: caps disk_flags=0x%x disk_max_mib=%u\n", caps.disk_flags, caps.disk_max_mib);
	CHECK(caps.disk_max_mib == (HVX_DISK_MAX_SPARSE >> 20), "disk_max_mib is %u", caps.disk_max_mib);
	if (ioctl(fd, HVX_CREATE_VM, &cfg) < 0) { perror("HVX_CREATE_VM"); return 1; }

	dk = (struct hvx_disk){ .len = 8ULL << 30, .flags = HVX_DISK_NO_IDMAP };
	CHECK(ioctl(fd, HVX_SET_DISK, &dk) < 0 && errno == EINVAL, "a full image of 8 GiB is refused");
	dk = (struct hvx_disk){ .len = (32ULL << 30) + PG, .flags = HVX_DISK_NO_IDMAP | HVX_DISK_SPARSE };
	CHECK(ioctl(fd, HVX_SET_DISK, &dk) < 0 && errno == EINVAL, "a sparse image above 32 GiB is refused");

	dk = (struct hvx_disk){ .len = BIG, .flags = HVX_DISK_NO_IDMAP | HVX_DISK_SPARSE };
	if (ioctl(fd, HVX_SET_DISK, &dk) < 0) { perror("HVX_SET_DISK sparse 16 GiB"); return 1; }
	bits = calloc(npages / 64, 8);
	buf = calloc(1, 2 * PG);
	if (!bits || !buf) return 1;
	CHECK(present(fd, npages, bits) == 0, "a new sparse image of 16 GiB has no page");

	disk = mmap(NULL, BIG, PROT_READ | PROT_WRITE, MAP_SHARED, fd, (off_t)HVX_DISK_MMAP_PGOFF * 4096);
	if (disk == MAP_FAILED) { perror("mmap disk"); return 1; }
	disk[7] = 0x11;
	disk[(5ULL << 30) + 123] = 0x22;
	disk[BIG - 1] = 0x33;
	CHECK(present(fd, npages, bits) == 3, "three written pages hold memory");
	CHECK(bit(bits, 0) && bit(bits, (5ULL << 30) / PG) && bit(bits, npages - 1) && !bit(bits, 1),
	      "the map names the three pages");
	CHECK(disk[7] == 0x11 && disk[(5ULL << 30) + 123] == 0x22 && disk[BIG - 1] == 0x33,
	      "the bytes read back");

	/* HVX_GET_DISK of the first two pages: page 1 was never written */
	memset(buf, 0xee, 2 * PG);
	dk = (struct hvx_disk){ .len = 2 * PG, .data = (uint64_t)(uintptr_t)buf };
	if (ioctl(fd, HVX_GET_DISK, &dk) < 0) { perror("HVX_GET_DISK"); return 1; }
	{
		int z = 1;
		for (uint64_t i = PG; i < 2 * PG; i++)
			z &= buf[i] == 0;
		CHECK(buf[7] == 0x11 && z && dk.len == BIG, "HVX_GET_DISK reads a page never written as zero");
	}
	CHECK(present(fd, npages, bits) == 3, "and leaves it without memory");

	/* the same size again keeps the image; a new size makes an empty one */
	dk = (struct hvx_disk){ .len = BIG, .flags = HVX_DISK_NO_IDMAP | HVX_DISK_SPARSE };
	CHECK(ioctl(fd, HVX_SET_DISK, &dk) == 0 && present(fd, npages, bits) == 3 && disk[7] == 0x11,
	      "HVX_SET_DISK of the same size without data keeps the image");
	munmap(disk, BIG);
	dk = (struct hvx_disk){ .len = 4 * PG, .flags = HVX_DISK_NO_IDMAP | HVX_DISK_SPARSE };
	CHECK(ioctl(fd, HVX_SET_DISK, &dk) == 0 && present(fd, 4, bits) == 0,
	      "a new size makes a new, empty sparse image");
	memset(buf, 0x44, 2 * PG);
	{
		uint8_t *four = calloc(1, 4 * PG);
		memcpy(four + PG, buf, PG);
		dk = (struct hvx_disk){ .len = 4 * PG, .data = (uint64_t)(uintptr_t)four,
					.flags = HVX_DISK_NO_IDMAP | HVX_DISK_SPARSE };
		CHECK(ioctl(fd, HVX_SET_DISK, &dk) == 0 && present(fd, 4, bits) == 4,
		      "HVX_SET_DISK with data writes every page");
		memset(four, 0, 4 * PG);
		dk = (struct hvx_disk){ .len = 4 * PG, .data = (uint64_t)(uintptr_t)four };
		CHECK(ioctl(fd, HVX_GET_DISK, &dk) == 0 && four[PG] == 0x44 && four[0] == 0,
		      "and the bytes read back");
		free(four);
	}

	/* a full image: every page present */
	dk = (struct hvx_disk){ .len = 1ULL << 20, .flags = HVX_DISK_NO_IDMAP };
	CHECK(ioctl(fd, HVX_SET_DISK, &dk) == 0 && present(fd, 256, bits) == 256,
	      "a full image of 1 MiB has every page");
	close(fd);

	if (fails) {
		printf("hvx_sparse_test: FAIL (%d checks)\n", fails);
		return 1;
	}
	printf("hvx_sparse_test: MILESTONE 451 PASS: sparse images up to %u MiB take memory only for "
	       "the pages written\n", caps.disk_max_mib);
	return 0;
}
