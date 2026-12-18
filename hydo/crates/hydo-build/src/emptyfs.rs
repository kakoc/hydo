//! Milestone 475 (tentative number): the empty ext4 file system of the Mac release, written by
//! hydo-build itself instead of by mke2fs in a helper VM.
//!
//! On the Mac, the data file system of an arm64 image and each service's volume are empty ext4
//! file systems. Until this milestone, `hydo build` booted a helper VM for each one, and the VM ran
//! the static arm64 mke2fs 1.47.0 of the release with hydo-build's options ([`crate::image`]'s
//! `mke2fs_args`: blocks of 4 KiB, no `metadata_csum`, `64bit`, `flex_bg` or `resize_inode`, a
//! journal of 16 MiB, the inode tables and the journal written out, a fixed UUID and hash seed).
//! The VM's clock starts at zero, and hydo-build sets the superblock's flag of signed directory
//! hashes to the x86 value. So the file system is a function of its size, its UUID and its seed
//! alone.
//!
//! [`write`] writes the same bytes. It places what mke2fs places for these options: the
//! superblock and its backups (groups 0, 1 and the powers of 3, 5 and 7), the group descriptors,
//! the bitmaps of each group with their padding, the inode tables, the root directory, `lost+found`
//! of 16 KiB, and the journal of 4,096 blocks with its superblock, in the group that mke2fs picks
//! near the middle of the file system. Everything else is zero, as mke2fs leaves it on the empty
//! file. Only the blocks that hold data are written, so the file stays sparse.
//!
//! The test `mac_datafs::` of hydo-build compares this writer with the helper VM's mke2fs over a
//! range of sizes. [`write`] answers `false` for a size outside that range (smaller than
//! [`MIN_MIB`], larger than [`MAX_MIB`]) or a layout it does not know, and the caller then boots
//! the helper VM as before.

use crate::fsx::io_fail;
use crate::Fail;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

/// The block size (`-b 4096`).
const BS: u64 = 4096;
/// The inode size of mke2fs's default profile.
const ISIZE: u64 = 256;
/// The journal's blocks (`-J size=16`).
const JBLOCKS: u64 = 4096;
/// The first inode that is not reserved; `lost+found` gets it.
const LPF_INO: u64 = 11;
/// The smallest size that the test `mac_datafs::` compares with the helper VM. mke2fs refuses
/// 34 MiB and less: its journal of 16 MiB would take more than half of the free blocks.
pub const MIN_MIB: u64 = 35;
/// The largest size that the test `mac_datafs::` compares with the helper VM.
pub const MAX_MIB: u64 = 6144;

/// Where mke2fs puts each part of the file system.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The file system's blocks (the file's, less a last group that is too small to keep).
    pub blocks: u64,
    pub blocks_per_group: u64,
    pub groups: u64,
    pub inodes_per_group: u64,
    /// The inode table's blocks in each group.
    pub itable_blocks: u64,
    /// The group descriptor table's blocks (32 bytes for each group).
    pub desc_blocks: u64,
    pub reserved_blocks: u64,
    /// The root directory's block; `lost+found` has the four blocks after it.
    pub root_block: u64,
    /// The journal's first block.
    pub journal: u64,
}

/// Whether group `g` holds a copy of the superblock (`sparse_super`).
fn has_super(g: u64) -> bool {
    if g <= 1 {
        return true;
    }
    if g.is_multiple_of(2) {
        return false;
    }
    [3u64, 5, 7].iter().any(|&p| {
        let mut x = p;
        while x < g {
            x *= p;
        }
        x == g
    })
}

impl Layout {
    fn group_first(&self, g: u64) -> u64 {
        g * self.blocks_per_group
    }
    fn group_blocks(&self, g: u64) -> u64 {
        if g + 1 == self.groups {
            self.blocks - self.group_first(g)
        } else {
            self.blocks_per_group
        }
    }
    /// The group's block bitmap; its inode bitmap and its inode table follow it.
    fn bitmap(&self, g: u64) -> u64 {
        self.group_first(g)
            + if has_super(g) {
                1 + self.desc_blocks
            } else {
                0
            }
    }
    /// The blocks of the group's own tables (the superblock's copy, the descriptors, the bitmaps
    /// and the inode table).
    fn meta(&self, g: u64) -> u64 {
        self.bitmap(g) - self.group_first(g) + 2 + self.itable_blocks
    }
    fn inodes(&self) -> u64 {
        self.inodes_per_group * self.groups
    }
}

/// mke2fs 1.47.0's layout for a file of `mib` MiB with hydo-build's options, or `None` when the
/// size is outside [`MIN_MIB`]..=[`MAX_MIB`] or the layout is one this writer does not make.
pub fn layout(mib: u64) -> Option<Layout> {
    if !(MIN_MIB..=MAX_MIB).contains(&mib) {
        return None;
    }
    let dev = mib * (1 << 20) / BS;
    // the profile's size types: "floppy" under 3 MiB, "small" under 512 MiB, else the default
    let meg = (1 << 20) / BS;
    let ratio = if dev < 3 * meg {
        8192
    } else if dev < 512 * meg {
        4096
    } else {
        16384
    };
    let inodes_wanted = (dev * BS / ratio).max(LPF_INO + 1);
    // mke2fs: reserved_ratio (5.0) * blocks / 100.0, as a double cut to an integer
    let r_param = (5.0 * dev as f64 / 100.0) as u64;
    let mut r = r_param;
    let mut bpg = BS * 8;
    let mut blocks = dev;
    // ext2fs_initialize: a last group too small for its tables is dropped, and a group count that
    // needs more than one bitmap of inodes per group makes the groups 8 blocks smaller
    let (groups, ipg, itb, desc_blocks) = loop {
        let groups = blocks.div_ceil(bpg);
        let desc_blocks = groups.div_ceil(BS / 32);
        let ipg = inodes_wanted.div_ceil(groups);
        if ipg > BS * 8 {
            if bpg < 256 {
                return None;
            }
            bpg -= 8;
            blocks = dev;
            continue;
        }
        let itb = (ipg * ISIZE).div_ceil(BS);
        let ipg = (itb * BS / ISIZE).max(8) & !7;
        let itb = (ipg * ISIZE).div_ceil(BS);
        if desc_blocks > bpg * 3 / 4 || 3 + itb + desc_blocks > bpg {
            return None;
        }
        let mut last = 2 + itb;
        if has_super(groups - 1) {
            last += 1 + desc_blocks;
        }
        let rem = blocks % bpg;
        if groups == 1 && rem != 0 && rem < last {
            return None;
        }
        if rem != 0 && rem < last + 50 {
            blocks -= rem;
            let ratio = 100.0 * r_param as f64 / dev as f64;
            r = (ratio * blocks as f64 / 100.0) as u64;
            continue;
        }
        break (groups, ipg, itb, desc_blocks);
    };
    if ipg < LPF_INO || groups >= 1 << 16 {
        return None;
    }
    let mut l = Layout {
        blocks,
        blocks_per_group: bpg,
        groups,
        inodes_per_group: ipg,
        itable_blocks: itb,
        desc_blocks,
        reserved_blocks: r,
        root_block: 0,
        journal: 0,
    };
    // mke2fs makes a journal only when it fits in half of the free blocks
    let free: u64 = (0..groups).map(|g| l.group_blocks(g) - l.meta(g)).sum();
    if blocks < 2048 || JBLOCKS > free / 2 {
        return None;
    }
    // the root directory and lost+found (1 + 4 blocks) take the first free blocks of group 0
    l.root_block = l.meta(0);
    if l.meta(0) + 5 > l.group_blocks(0) {
        return None;
    }
    let free_of = |g: u64| l.group_blocks(g) - l.meta(g) - if g == 0 { 5 } else { 0 };
    // the journal: the group near the middle with the most free blocks (the first of equals)
    let mid = (blocks / 2) / bpg;
    let start = mid.saturating_sub(1);
    let end = if mid + 1 < groups { mid + 1 } else { mid };
    let mut jg = start;
    for g in start + 1..=end {
        if free_of(g) > free_of(jg) {
            jg = g;
        }
    }
    // from the group's first free block, in one run of free blocks within the group
    if free_of(jg) < JBLOCKS {
        return None;
    }
    l.journal = l.group_first(jg) + l.group_blocks(jg) - free_of(jg);
    Some(l)
}

fn put16(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 2].copy_from_slice(&(v as u16).to_le_bytes());
}

fn put32(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 4].copy_from_slice(&(v as u32).to_le_bytes());
}

fn set_bits(b: &mut [u8], from: u64, to: u64) {
    for i in from..to {
        b[(i / 8) as usize] |= 1 << (i % 8);
    }
}

/// The 16 bytes of a UUID written as 8-4-4-4-12 hexadecimal digits (as uuid_parse reads it).
fn uuid_bytes(s: &str) -> Option<[u8; 16]> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.iter().map(|p| p.len()).collect::<Vec<_>>() != [8, 4, 4, 4, 12] {
        return None;
    }
    let hex: String = parts.concat();
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(hex.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// An inode of 256 bytes with an extent tree of one extent in the inode.
fn inode(mode: u64, size: u64, links: u64, start: u64, len: u64) -> Vec<u8> {
    let mut b = vec![0u8; ISIZE as usize];
    put16(&mut b, 0x00, mode);
    put32(&mut b, 0x04, size & 0xFFFF_FFFF);
    put16(&mut b, 0x1A, links);
    put32(&mut b, 0x1C, len * BS / 512);
    put32(&mut b, 0x20, 0x80000); // EXT4_EXTENTS_FL
    put32(&mut b, 0x6C, size >> 32);
    put16(&mut b, 0x80, 32); // i_extra_isize
    i_block(&mut b[0x28..0x28 + 60], start, len);
    b
}

/// An extent header (depth 0, room for 4 extents) and one extent of `len` blocks from `start`.
fn i_block(b: &mut [u8], start: u64, len: u64) {
    put16(b, 0, 0xF30A);
    put16(b, 2, 1);
    put16(b, 4, 4);
    put16(b, 16, len);
    put16(b, 18, start >> 32);
    put32(b, 20, start & 0xFFFF_FFFF);
}

/// A directory entry; the last one of a block takes the rest of it.
fn dirent(b: &mut [u8], at: usize, ino: u64, rec: u64, name: &[u8]) {
    put32(b, at, ino);
    put16(b, at + 4, rec);
    b[at + 6] = name.len() as u8;
    b[at + 7] = 2; // EXT2_FT_DIR
    b[at + 8..at + 8 + name.len()].copy_from_slice(name);
}

/// The blocks of the empty file system that are not all zeros, by block number.
pub fn blocks(l: &Layout, uuid: &[u8; 16], seed: &[u8; 16]) -> BTreeMap<u64, Vec<u8>> {
    let mut out: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let bs = BS as usize;
    let jg = l.journal / l.blocks_per_group;
    // the root directory, lost+found and the journal superblock
    let mut root = vec![0u8; bs];
    dirent(&mut root, 0, 2, 12, b".");
    dirent(&mut root, 12, 2, 12, b"..");
    dirent(&mut root, 24, LPF_INO, BS - 24, b"lost+found");
    out.insert(l.root_block, root);
    let mut lpf = vec![0u8; bs];
    dirent(&mut lpf, 0, LPF_INO, 12, b".");
    dirent(&mut lpf, 12, 2, BS - 12, b"..");
    out.insert(l.root_block + 1, lpf);
    for k in 2..5 {
        let mut empty = vec![0u8; bs];
        put16(&mut empty, 4, BS);
        out.insert(l.root_block + k, empty);
    }
    let mut jsb = vec![0u8; bs];
    for (o, v) in [
        (0x00, 0xC03B_3998u32), // JBD2_MAGIC_NUMBER
        (0x04, 4),              // JBD2_SUPERBLOCK_V2
        (0x0C, BS as u32),
        (0x10, JBLOCKS as u32),
        (0x14, 1), // s_first
        (0x18, 1), // s_sequence
        (0x40, 1), // s_nr_users
    ] {
        jsb[o..o + 4].copy_from_slice(&v.to_be_bytes());
    }
    jsb[0x30..0x40].copy_from_slice(uuid);
    out.insert(l.journal, jsb);
    // the inodes: the root (2), the journal (8) and lost+found (11), in group 0's first table block
    let it0 = l.bitmap(0) + 2;
    let mut tbl = vec![0u8; bs];
    let journal = inode(0o100600, JBLOCKS * BS, 1, l.journal, JBLOCKS);
    for (ino, b) in [
        (2u64, inode(0o040755, BS, 3, l.root_block, 1)),
        (8, journal.clone()),
        (LPF_INO, inode(0o040700, 4 * BS, 2, l.root_block + 1, 4)),
    ] {
        let at = ((ino - 1) * ISIZE) as usize;
        tbl[at..at + ISIZE as usize].copy_from_slice(&b);
    }
    out.insert(it0, tbl);
    // each group's bitmaps and descriptor
    let mut gdt = vec![0u8; (l.desc_blocks * BS) as usize];
    let (mut free_blocks, ipg) = (0u64, l.inodes_per_group);
    for g in 0..l.groups {
        let first = l.group_first(g);
        let mut used = l.meta(g);
        if g == 0 {
            used += 5;
        }
        let mut bb = vec![0xFFu8; bs];
        bb[..(l.blocks_per_group / 8) as usize].fill(0);
        set_bits(&mut bb, 0, used);
        if g == jg {
            let j = l.journal - first;
            set_bits(&mut bb, j, j + JBLOCKS);
            used += JBLOCKS;
        }
        if g + 1 == l.groups {
            let n = l.blocks % l.blocks_per_group;
            if n != 0 {
                set_bits(&mut bb, n, BS * 8);
            }
        }
        out.insert(l.bitmap(g), bb);
        let mut ib = vec![0xFFu8; bs];
        ib[..(ipg / 8) as usize].fill(0);
        if g == 0 {
            set_bits(&mut ib, 0, LPF_INO);
        }
        out.insert(l.bitmap(g) + 1, ib);
        let free = l.group_blocks(g) - used;
        free_blocks += free;
        let d = &mut gdt[(g * 32) as usize..(g * 32 + 32) as usize];
        put32(d, 0x00, l.bitmap(g));
        put32(d, 0x04, l.bitmap(g) + 1);
        put32(d, 0x08, l.bitmap(g) + 2);
        put16(d, 0x0C, free);
        put16(d, 0x0E, if g == 0 { ipg - LPF_INO } else { ipg });
        put16(d, 0x10, if g == 0 { 2 } else { 0 });
        put16(d, 0x12, 4); // EXT2_BG_INODE_ZEROED
    }
    // the superblock
    let mut sb = vec![0u8; 1024];
    let overhead: u64 = (0..l.groups).map(|g| l.meta(g)).sum::<u64>() + JBLOCKS;
    for (o, v) in [
        (0x00, l.inodes()),
        (0x04, l.blocks),
        (0x08, l.reserved_blocks),
        (0x0C, free_blocks),
        (0x10, l.inodes() - LPF_INO),
        (0x18, 2), // log2(block size) - 10
        (0x1C, 2),
        (0x20, l.blocks_per_group),
        (0x24, l.blocks_per_group),
        (0x28, ipg),
        (0x4C, 1),       // EXT2_DYNAMIC_REV
        (0x54, LPF_INO), // s_first_ino
        (0x5C, 0x2C),    // has_journal, ext_attr, dir_index
        (0x60, 0x42),    // filetype, extents
        (0x64, 0x6B),    // sparse_super, large_file, huge_file, dir_nlink, extra_isize
        (0xE0, 8),       // the journal's inode
        (0x100, 0x0C),   // user_xattr, acl
        (0x14C, JBLOCKS * BS),
        (0x160, 1), // signed directory hashes (the x86 value, as a Linux build records it)
        (0x248, overhead),
    ] {
        put32(&mut sb, o, v);
    }
    for (o, v) in [
        (0x36, 0xFFFF), // s_max_mnt_count -1
        (0x38, 0xEF53),
        (0x3A, 1), // EXT2_VALID_FS
        (0x3C, 1), // EXT2_ERRORS_CONTINUE
        (0x58, ISIZE),
        (0x15C, 32),
        (0x15E, 32),
    ] {
        put16(&mut sb, o, v);
    }
    sb[0x68..0x78].copy_from_slice(uuid);
    sb[0xEC..0xFC].copy_from_slice(seed);
    sb[0xFC] = 1; // half_md4
    sb[0xFD] = 1; // EXT3_JNL_BACKUP_BLOCKS
    sb[0x10C..0x10C + 60].copy_from_slice(&journal[0x28..0x28 + 60]);
    // s_kbytes_written: 1 from mke2fs, the bitmaps' writes, and the superblock with the descriptors
    let kib = 1 + l.groups * 2 * BS / 1024 + (l.desc_blocks + 1) / (BS / 1024);
    sb[0x178..0x180].copy_from_slice(&kib.to_le_bytes());
    for g in (0..l.groups).filter(|&g| has_super(g)) {
        let first = l.group_first(g);
        let mut b0 = vec![0u8; bs];
        if g == 0 {
            b0[1024..2048].copy_from_slice(&sb);
        } else {
            // a copy is written with the state "not clean", its group's number, and the flag of
            // unsigned directory hashes that the arm64 mke2fs recorded (hydo-build sets the
            // x86 value in the primary superblock only)
            let mut copy = sb.clone();
            put16(&mut copy, 0x3A, 0);
            put16(&mut copy, 0x5A, g);
            put32(&mut copy, 0x160, 2);
            b0[..1024].copy_from_slice(&copy);
        }
        out.insert(first, b0);
        for k in 0..l.desc_blocks {
            out.insert(
                first + 1 + k,
                gdt[(k * BS) as usize..((k + 1) * BS) as usize].to_vec(),
            );
        }
    }
    out.retain(|_, b| b.iter().any(|&x| x != 0));
    out
}

/// Writes the empty file system of `mib` MiB to `out` (a new file of that size) with the bytes of
/// the helper VM's mke2fs, or answers `false` and writes nothing when [`layout`] does not know the
/// size or the UUID or seed is not one.
pub fn write(out: &Path, mib: u64, uuid: &str, seed: &str) -> Result<bool, Fail> {
    let (Some(l), Some(u), Some(s)) = (layout(mib), uuid_bytes(uuid), uuid_bytes(seed)) else {
        return Ok(false);
    };
    let mut f = fs::File::create(out).map_err(|e| io_fail("cannot write", out, e))?;
    f.set_len(mib << 20)
        .map_err(|e| io_fail("cannot size", out, e))?;
    for (blk, b) in blocks(&l, &u, &s) {
        f.seek(SeekFrom::Start(blk * BS))
            .and_then(|_| f.write_all(&b))
            .map_err(|e| io_fail("cannot write", out, e))?;
    }
    f.flush().map_err(|e| io_fail("cannot write", out, e))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layouts_of_the_sizes_the_examples_use() {
        // the helper VM's mke2fs made these (Milestone 475's samples)
        let l = layout(64).unwrap();
        assert_eq!(
            (l.blocks, l.groups, l.inodes_per_group, l.itable_blocks),
            (16384, 1, 16384, 1024)
        );
        assert_eq!(
            (l.reserved_blocks, l.root_block, l.journal),
            (819, 1028, 1033)
        );
        let l = layout(1000).unwrap();
        assert_eq!((l.blocks, l.groups, l.inodes_per_group), (256000, 8, 8000));
        assert_eq!((l.root_block, l.journal), (504, 66038));
        let l = layout(3000).unwrap();
        assert_eq!(
            (l.groups, l.inodes_per_group, l.reserved_blocks),
            (24, 8000, 38400)
        );
    }

    #[test]
    fn the_superblock_counts_and_the_sizes_it_leaves_to_the_helper_vm() {
        let u = uuid_bytes("00000000-0000-0000-0000-000000001234").unwrap();
        let s = uuid_bytes("00000000-0000-0000-0000-00000000abcd").unwrap();
        for (mib, free, kib, overhead) in [
            (64u64, 11255u64, 9u64, 5124u64),
            (65, 11495, 9, 5140),
            (200, 43891, 17, 7304),
            (1000, 247873, 65, 8122),
            (3000, 751839, 193, 16156),
        ] {
            let l = layout(mib).unwrap();
            let b = blocks(&l, &u, &s);
            let sb = &b[&0][1024..2048];
            let u32_at = |o: usize| u32::from_le_bytes(sb[o..o + 4].try_into().unwrap()) as u64;
            assert_eq!(
                (u32_at(0x0C), u32_at(0x178), u32_at(0x248)),
                (free, kib, overhead),
                "{mib} MiB"
            );
        }
        assert!(layout(MIN_MIB - 1).is_none() && layout(MAX_MIB + 1).is_none());
        assert_eq!(uuid_bytes("not-a-uuid"), None);
    }

    #[test]
    fn the_groups_with_a_superblock() {
        let g: Vec<u64> = (0..60).filter(|&g| has_super(g)).collect();
        assert_eq!(g, [0, 1, 3, 5, 7, 9, 25, 27, 49]);
    }
}
