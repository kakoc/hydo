//! The resources of a stop (Milestone 406, docs/design/resource-account.md): each process's
//! threads, resident memory and open files, and each mounted ext4 file system's use, read from
//! the stop's dump (`DUMP`) as the kernel keeps them. Nothing runs in the guest, so reading a
//! stop moves no fingerprint.
//!
//! - A process is a thread group of the kernel's task list. Its resident memory is
//!   `mm->rss_stat` (file, anonymous and shared memory pages, each a per-CPU counter summed over
//!   the CPUs), its open files the bits of `files->fdt->open_fds`, and its standard output the
//!   path of its file descriptor 1, which tells the hydo service whose log it writes.
//! - The guest's memory (Milestone 487, tentative number) is what `/proc/meminfo` names
//!   `MemTotal` and `MemAvailable`: `_totalram_pages`, and `si_mem_available`'s sum of the free
//!   pages less the kernel's reserve, the file pages and the reclaimable slab, each less the
//!   part below the zones' low watermarks, from the global counters `vm_zone_stat` and
//!   `vm_node_stat`. Their indexes are enumerators of the kernel's BTF. The CPUs' deltas not
//!   yet folded into the counters are left out, a few pages each.
//! - A file system is a `super_block` of the kernel's list `super_blocks`. An ext4 file system's
//!   use is what `statfs` gives (`df`): the blocks of its on-disk superblock less the overhead,
//!   the free clusters of `s_freeclusters_counter` less the delayed ones, and the reserved
//!   blocks. ext4's layouts come from the kernel's BTF, or, when ext4 is a module (hvx's guest
//!   kernel), from the module's own BTF, which the kernel keeps in memory (`btf_modules`).

use super::btf::Btf;
use super::mem::{Dump, Paged, Space};
use super::{kernel, kernel_parsed, linux, service_of, Kernel, Parsed};
use std::collections::BTreeMap;
use std::path::Path;

/// One process (thread group) at the stop.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Proc {
    pub pid: u64,
    /// Milestone 568 (tentative number): its parent's process id (`real_parent->tgid`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ppid: Option<u64>,
    pub comm: String,
    /// The path of its program (`mm->exe_file`), within its file system.
    pub program: Option<String>,
    pub threads: u64,
    /// Resident memory in KiB (file, anonymous and shared memory pages).
    pub rss_kib: Option<u64>,
    /// Open file descriptors.
    pub open_files: Option<u64>,
    /// Milestone 568 (tentative number): its anonymous memory in KiB (`MM_ANONPAGES` of
    /// `rss_stat`), the part of the resident memory that a leaked buffer grows: the shared memory
    /// of a database's buffer pool and the mapped files are left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anon_kib: Option<u64>,
    /// Milestone 568 (tentative number): the open file descriptors that are sockets (the mode of
    /// each descriptor's inode is `S_IFSOCK`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sockets: Option<u64>,
    /// The path of its file descriptor 1, within its file system.
    pub stdout: Option<String>,
    /// `HYDO_SVC` of its environment.
    pub service_env: Option<String>,
}

/// One mounted file system at the stop.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fs {
    /// The kernel's name of its device (`vda5`).
    pub dev: String,
    pub fstype: String,
    /// What `df` shows, in KiB: the size, the used part, and what an unprivileged process may
    /// still write (the reserved blocks left out).
    pub size_kib: u64,
    pub used_kib: u64,
    pub avail_kib: u64,
    pub inodes: u64,
    pub inodes_used: u64,
}

/// The guest's memory at the stop, in KiB: `MemTotal` and `MemAvailable` of `/proc/meminfo`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MemUse {
    pub total_kib: u64,
    pub available_kib: u64,
}

/// The resources of one stop.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Account {
    pub engine: String,
    pub procs: Vec<Proc>,
    pub fs: Vec<Fs>,
    /// The guest's memory (None: the kernel's counters could not be read).
    pub mem: Option<MemUse>,
    /// What could not be read, one sentence each.
    pub notes: Vec<String>,
}

/// `struct percpu_counter`'s layout: its count, and its per-CPU deltas (absent in a kernel
/// without SMP, whose counter is the count alone).
struct Pc {
    count: u64,
    counters: Option<u64>,
    size: u64,
}

impl Pc {
    fn of(b: &Btf) -> Option<Pc> {
        Some(Pc {
            count: b.off("percpu_counter", "count")?,
            counters: b.off("percpu_counter", "counters"),
            size: b.struct_size("percpu_counter")?,
        })
    }

    /// `percpu_counter_sum`: the count and each CPU's delta.
    fn sum(&self, k: &dyn Space, cpus: &[u64], at: u64) -> Option<i64> {
        let mut v = k.u64(at + self.count)? as i64;
        if let Some(c) = self.counters {
            let p = k.u64(at + c)?;
            if p != 0 {
                for o in cpus {
                    v += k.u32(p.wrapping_add(*o))? as i32 as i64;
                }
            }
        }
        Some(v)
    }
}

/// The offsets of each CPU's per-CPU area (`__per_cpu_offset`); a kernel without SMP has one
/// area at the variables' own addresses.
fn cpu_offsets(k: &dyn Space, syms: &linux::KSyms, n: usize) -> Vec<u64> {
    match syms.get("__per_cpu_offset") {
        Some(pco) => (0..n.max(1) as u64)
            .filter_map(|i| k.u64(pco + i * 8))
            .collect(),
        None => vec![0],
    }
}

/// The members of a list whose head is at `head`, as the addresses of their `list_head`s.
fn list(k: &dyn Space, head: u64, max: usize) -> Vec<u64> {
    let mut out = Vec::new();
    let mut p = k.u64(head);
    while let Some(n) = p {
        if n == head || n == 0 || out.len() >= max {
            break;
        }
        out.push(n);
        p = k.u64(n);
    }
    out
}

/// Read the resources of the stop in `dump`, with the guest kernel's `System.map` and, for a
/// kernel that keeps no BTF in its image, its layouts.
pub fn read(dump: &Path, kernel_map: &str, kernel_btf: Option<&[u8]>) -> Result<Account, String> {
    read_dump(&Dump::open(dump)?, kernel_map, kernel_btf)
}

/// [`read`] of a dump already open: a file, or the guest RAM of an engine that reads the account
/// itself (Milestone 511, tentative number: the Mac engine's `RESOURCES`).
pub fn read_dump(
    d: &Dump<'_>,
    kernel_map: &str,
    kernel_btf: Option<&[u8]>,
) -> Result<Account, String> {
    read_kernel(d, kernel(d, kernel_map, kernel_btf)?)
}

/// [`read_dump`] with the kernel's files parsed before (the Mac engine parses them once).
pub fn read_parsed(d: &Dump<'_>, p: &Parsed) -> Result<Account, String> {
    read_kernel(d, kernel_parsed(d, p)?)
}

/// [`read_parsed`] that keeps the layouts of a kernel with its BTF in its image (Milestone 537,
/// tentative number: hvx's guest kernel): the first stop's are parsed from its RAM, as
/// [`read_parsed`] parses them at every stop, and kept in `p` for the next stops of the same
/// kernel. The BTF is a part of the kernel's image that does not change while it runs, so every
/// account is the one [`read_parsed`] gives.
pub fn read_keeping(d: &Dump<'_>, p: &mut Parsed) -> Result<Account, String> {
    let kn = kernel_parsed(d, p)?;
    if p.btf.is_none() {
        p.btf = Some(kn.btf.clone());
    }
    read_kernel(d, kn)
}

fn read_kernel(d: &Dump<'_>, kn: Kernel<'_>) -> Result<Account, String> {
    let cpus = cpu_offsets(&kn.k, &kn.syms, d.vcpus.len());
    let mut out = Account {
        engine: d.engine.clone(),
        ..Account::default()
    };
    out.procs = procs(d, &kn, &cpus, &mut out.notes);
    out.fs = filesystems(&kn, &cpus, &mut out.notes);
    out.mem = memory(&kn);
    Ok(out)
}

/// The guest's `MemTotal` and `MemAvailable` (the module documentation): `si_mem_available` of
/// Linux 6.6 over the global counters, with 4 KiB pages.
fn memory(kn: &Kernel) -> Option<MemUse> {
    let (k, b, syms) = (&kn.k, &kn.btf, &kn.syms);
    let total = k.u64(syms.get("_totalram_pages")?)?;
    let counter = |table: &str, item: &str| -> Option<u64> {
        let i = b.enumerator(item)?;
        let v = k.u64(syms.get(table)? + i as u64 * 8)? as i64;
        Some(v.max(0) as u64)
    };
    let free = counter("vm_zone_stat", "NR_FREE_PAGES")?;
    let file =
        counter("vm_node_stat", "NR_ACTIVE_FILE")? + counter("vm_node_stat", "NR_INACTIVE_FILE")?;
    let slab = counter("vm_node_stat", "NR_SLAB_RECLAIMABLE_B")?
        + counter("vm_node_stat", "NR_KERNEL_MISC_RECLAIMABLE").unwrap_or(0);
    let reserve = syms
        .get("totalreserve_pages")
        .and_then(|a| k.u64(a))
        .unwrap_or(0);
    let low = low_watermarks(kn).unwrap_or(0);
    let avail =
        free.saturating_sub(reserve) + file - (file / 2).min(low) + slab - (slab / 2).min(low);
    Some(MemUse {
        total_kib: total * 4,
        available_kib: avail * 4,
    })
}

/// The sum of the zones' low watermarks with their boosts (`wmark_low` of `si_mem_available`), of
/// the one memory node (`contig_page_data`, or `node_data[0]` of a kernel with NUMA).
fn low_watermarks(kn: &Kernel) -> Option<u64> {
    let (k, b, syms) = (&kn.k, &kn.btf, &kn.syms);
    let node = match syms.get("contig_page_data") {
        Some(a) => a,
        None => k.u64(syms.get("node_data")?)?,
    };
    let zones = node + b.off("pglist_data", "node_zones")?;
    let size = b.struct_size("zone")?;
    let wm = b.off("zone", "_watermark")? + b.enumerator("WMARK_LOW")? as u64 * 8;
    let boost = b.off("zone", "watermark_boost");
    let n = b.enumerator("__MAX_NR_ZONES")? as u64;
    let mut sum = 0;
    for z in 0..n {
        let at = zones + z * size;
        sum += k.u64(at + wm)? + boost.and_then(|o| k.u64(at + o)).unwrap_or(0);
    }
    Some(sum)
}

/// Every process with its own memory (no kernel thread), in the task list's order.
fn procs(d: &Dump<'_>, kn: &Kernel, cpus: &[u64], notes: &mut Vec<String>) -> Vec<Proc> {
    let (k, b, l) = (&kn.k, &kn.btf, &kn.l);
    let pc = Pc::of(b);
    let rss = b.member("mm_struct", "rss_stat");
    // since Linux 6.2 each counter of rss_stat is a percpu_counter; before, an atomic long
    let rss_pc = match (&pc, &rss) {
        (Some(p), Some(r)) => r.size >= 4 * p.size && p.size > 8,
        _ => false,
    };
    let files = b.off("task_struct", "files");
    let fdt = b.off("files_struct", "fdt");
    let max_fds = b.off("fdtable", "max_fds");
    let fd = b.off("fdtable", "fd");
    let open_fds = b.off("fdtable", "open_fds");
    // Milestone 568 (tentative number): each descriptor's inode's mode tells a socket
    let f_inode = b.off("file", "f_inode");
    let real_parent = b.off("task_struct", "real_parent");
    let i_mode = b.off("inode", "i_mode");
    if rss.is_none() {
        notes.push("the kernel's BTF has no mm_struct.rss_stat: no resident memory".into());
    }
    if files.is_none() || fdt.is_none() || open_fds.is_none() {
        notes.push("the kernel's BTF has no files_struct.fdt: no open files".into());
    }
    // thread groups in the list's order
    let mut groups: Vec<(u64, Vec<linux::Task>)> = Vec::new();
    let mut at: BTreeMap<u64, usize> = BTreeMap::new();
    for t in linux::tasks(k, l, kn.init_task) {
        if t.kthread || t.mm == 0 {
            continue;
        }
        match at.get(&t.pid) {
            Some(&i) => groups[i].1.push(t),
            None => {
                at.insert(t.pid, groups.len());
                groups.push((t.pid, vec![t]));
            }
        }
    }
    let mut out = Vec::new();
    for (pid, ts) in groups {
        let lead = ts.iter().find(|t| t.tid == pid).unwrap_or(&ts[0]);
        let mm = lead.mm;
        let mut p = Proc {
            pid,
            comm: lead.comm.clone(),
            program: linux::exe_path(k, l, mm),
            threads: ts.len() as u64,
            ppid: real_parent
                .and_then(|o| k.u64(lead.addr + o))
                .filter(|&a| a != 0)
                .and_then(|a| k.u32(a + l.tgid))
                .map(u64::from),
            ..Proc::default()
        };
        if let Some(r) = &rss {
            // MM_FILEPAGES, MM_ANONPAGES and MM_SHMEMPAGES (get_mm_rss); MM_SWAPENTS is 2
            let base = mm + r.off;
            let counter = |i: u64| match (&pc, rss_pc) {
                (Some(pc), true) => pc.sum(k, cpus, base + i * pc.size).map(|v| v.max(0)),
                _ => k.u64(base + i * 8).map(|v| (v as i64).max(0)),
            };
            let pages: Option<i64> = [0u64, 1, 3].iter().map(|&i| counter(i)).sum();
            p.rss_kib = pages.map(|n| n as u64 * 4);
            p.anon_kib = counter(1).map(|n| n as u64 * 4);
        }
        if let (Some(f), Some(fdt), Some(open_fds)) = (files, fdt, open_fds) {
            let table = k
                .u64(lead.addr + f)
                .filter(|&x| x != 0)
                .and_then(|fs| k.u64(fs + fdt))
                .filter(|&x| x != 0);
            if let Some(t) = table {
                let n = max_fds.and_then(|o| k.u32(t + o)).unwrap_or(0) as u64;
                // at most 2^20 descriptors are counted
                let words = n.div_ceil(64).min(1 << 14) as usize;
                let bits: Option<Vec<u64>> = k
                    .u64(t + open_fds)
                    .and_then(|bits| k.bytes(bits, words * 8))
                    .map(|v| {
                        v.chunks_exact(8)
                            .map(|c| u64::from_le_bytes(c.try_into().unwrap_or([0; 8])))
                            .collect()
                    });
                p.open_files = bits
                    .as_ref()
                    .map(|b| b.iter().map(|w| w.count_ones() as u64).sum());
                if let (Some(bits), Some(fd), Some(fi), Some(im)) = (&bits, fd, f_inode, i_mode) {
                    p.sockets = k
                        .u64(t + fd)
                        .filter(|&a| a != 0)
                        .map(|arr| sockets(k, arr, bits, fi, im));
                }
                if n > 1 {
                    p.stdout = fd
                        .and_then(|o| k.u64(t + o))
                        .and_then(|arr| k.u64(arr + 8))
                        .filter(|&f| f != 0)
                        .and_then(|f| linux::file_path(k, l, f));
                }
            }
        }
        if let Some(pgd) = k.u64(mm + l.mm_pgd).and_then(|v| k.gpa(v)) {
            let space = Paged {
                m: d,
                arch: kn.arch,
                root: pgd,
            };
            p.service_env = service_of(k, b, &space, mm);
        }
        out.push(p);
    }
    out
}

/// The `S_IFMT` bits of an inode's mode.
const S_IFMT: u32 = 0o170000;
/// A socket's `S_IFMT` bits.
const S_IFSOCK: u32 = 0o140000;

/// Milestone 568 (tentative number): how many of the open descriptors `bits` (the words of
/// `open_fds`) of the descriptor array `arr` are sockets. A descriptor whose file or inode cannot
/// be read is not counted.
fn sockets(k: &dyn Space, arr: u64, bits: &[u64], f_inode: u64, i_mode: u64) -> u64 {
    let mut n = 0;
    for (w, word) in bits.iter().enumerate() {
        let mut b = *word;
        while b != 0 {
            let i = w as u64 * 64 + b.trailing_zeros() as u64;
            b &= b - 1;
            let mode = k
                .u64(arr + i * 8)
                .filter(|&f| f != 0)
                .and_then(|f| k.u64(f + f_inode))
                .filter(|&ino| ino != 0)
                .and_then(|ino| k.u32(ino + i_mode));
            if mode.is_some_and(|m| (m & 0xffff) & S_IFMT == S_IFSOCK) {
                n += 1;
            }
        }
    }
    n
}

/// ext4's layouts: the kernel's own BTF when ext4 is built in, else the ext4 module's BTF that
/// the kernel keeps (`btf_modules`), read on top of the kernel's.
fn ext4_btf(kn: &Kernel) -> Result<Option<Btf>, String> {
    if kn.btf.struct_size("ext4_sb_info").is_some() {
        return Ok(None);
    }
    let (k, b) = (&kn.k, &kn.btf);
    let head = kn
        .syms
        .get("btf_modules")
        .ok_or("ext4 is a module and the kernel keeps no modules' BTF (no btf_modules)")?;
    let need = |s: &str, m: &str| {
        b.off(s, m)
            .ok_or(format!("the kernel's BTF has no {s}.{m}"))
    };
    let (ml, mb) = (need("btf_module", "list")?, need("btf_module", "btf")?);
    let (name, data, size) = (
        need("btf", "name")?,
        need("btf", "data")?,
        need("btf", "data_size")?,
    );
    for n in list(k, head, 4096) {
        let Some(bt) = k.u64(n - ml + mb).filter(|&x| x != 0) else {
            continue;
        };
        if k.cstr(bt + name, 56).as_deref() != Some("ext4") {
            continue;
        }
        let (Some(p), Some(len)) = (k.u64(bt + data), k.u32(bt + size)) else {
            break;
        };
        let raw = k
            .bytes(p, len as usize)
            .ok_or("the ext4 module's BTF is not in guest RAM")?;
        return b.parse_split(&raw).map(Some);
    }
    Err("the ext4 module's BTF is not among the kernel's modules' BTF".into())
}

/// Every mounted ext4 file system, in the kernel's list's order (`super_blocks`).
fn filesystems(kn: &Kernel, cpus: &[u64], notes: &mut Vec<String>) -> Vec<Fs> {
    let (k, b) = (&kn.k, &kn.btf);
    let mut out = Vec::new();
    let Some(head) = kn.syms.get("super_blocks") else {
        notes.push("the kernel's System.map has no super_blocks: no file systems".into());
        return out;
    };
    let (Some(s_list), Some(s_id), Some(s_type), Some(s_info), Some(fs_name)) = (
        b.off("super_block", "s_list"),
        b.off("super_block", "s_id"),
        b.off("super_block", "s_type"),
        b.off("super_block", "s_fs_info"),
        b.off("file_system_type", "name"),
    ) else {
        notes.push("the kernel's BTF has no super_block layout: no file systems".into());
        return out;
    };
    let mut ext4: Option<Result<Option<Btf>, String>> = None;
    for n in list(k, head, 4096) {
        let sb = n - s_list;
        let ty = k
            .u64(sb + s_type)
            .and_then(|t| k.u64(t + fs_name))
            .and_then(|p| k.cstr(p, 32))
            .unwrap_or_default();
        if ty != "ext4" {
            continue;
        }
        let dev = k.cstr(sb + s_id, 32).unwrap_or_default();
        let lay = ext4.get_or_insert_with(|| ext4_btf(kn));
        let eb = match lay {
            Ok(Some(m)) => &*m,
            Ok(None) => b,
            Err(e) => {
                let why = format!("{dev}: {e}");
                if !notes.contains(&why) {
                    notes.push(why);
                }
                continue;
            }
        };
        let Some(sbi) = k.u64(sb + s_info).filter(|&x| x != 0) else {
            continue;
        };
        match ext4_use(k, eb, cpus, sbi) {
            Some(mut f) => {
                f.dev = dev;
                out.push(f);
            }
            None => notes.push(format!("{dev}: its ext4 counts could not be read")),
        }
    }
    out
}

/// `ext4_statfs` of the file system whose `ext4_sb_info` is at `sbi`.
fn ext4_use(k: &dyn Space, b: &Btf, cpus: &[u64], sbi: u64) -> Option<Fs> {
    let off = |m: &str| b.off("ext4_sb_info", m);
    let pc = Pc::of(b)?;
    let es = k.u64(sbi + off("s_es")?)?;
    let raw = k.bytes(es, 0x160)?;
    let le32 = |o: usize| u32::from_le_bytes(raw[o..o + 4].try_into().unwrap_or([0; 4])) as u64;
    // the on-disk superblock: the 64-bit feature (INCOMPAT_64BIT) gives the high halves
    let wide = le32(0x60) & 0x80 != 0;
    let hi = |o: usize| if wide { le32(o) << 32 } else { 0 };
    let blocks = le32(0x4) | hi(0x150);
    let r_blocks = le32(0x8) | hi(0x154);
    let bsize = 1024u64 << le32(0x18).min(16);
    let inodes = le32(0x0);
    let cb = k.u32(sbi + off("s_cluster_bits")?)? as u64 & 63;
    let overhead = off("s_overhead").and_then(|o| k.u64(sbi + o)).unwrap_or(0);
    let free = pc
        .sum(k, cpus, sbi + off("s_freeclusters_counter")?)?
        .max(0) as u64;
    let dirty = pc
        .sum(k, cpus, sbi + off("s_dirtyclusters_counter")?)?
        .max(0) as u64;
    let ifree = pc.sum(k, cpus, sbi + off("s_freeinodes_counter")?)?.max(0) as u64;
    let resv = off("s_resv_clusters")
        .and_then(|o| k.u64(sbi + o))
        .unwrap_or(0);
    let total = blocks.saturating_sub(overhead << cb);
    let bfree = free.saturating_sub(dirty) << cb;
    let bavail = bfree.saturating_sub(r_blocks + (resv << cb));
    let kib = |n: u64| n * bsize / 1024;
    Some(Fs {
        dev: String::new(),
        fstype: "ext4".into(),
        size_kib: kib(total),
        used_kib: kib(total.saturating_sub(bfree)),
        avail_kib: kib(bavail),
        inodes,
        inodes_used: inodes.saturating_sub(ifree),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stacks::btf;

    const KM: u64 = 0xffff_ffff_8000_0000;

    fn layouts() -> Vec<u8> {
        btf::tests::structs_and_enumerators(
            &[
                (
                    "task_struct",
                    0x200,
                    &[
                        ("tasks", 0x10, "long"),
                        ("pid", 0x20, "long"),
                        ("tgid", 0x24, "long"),
                        ("comm", 0x30, "long"),
                        ("__state", 0x40, "long"),
                        ("flags", 0x44, "long"),
                        ("stack", 0x48, "long"),
                        ("mm", 0x50, "long"),
                        ("signal", 0x58, "long"),
                        ("thread_node", 0x60, "long"),
                        ("files", 0x70, "long"),
                        ("thread", 0x100, "thread_struct"),
                    ],
                ),
                ("thread_struct", 8, &[("sp", 0, "long")]),
                ("signal_struct", 0x40, &[("thread_head", 0x10, "long")]),
                (
                    "mm_struct",
                    0x80,
                    &[
                        ("pgd", 0, "long"),
                        ("exe_file", 8, "long"),
                        ("rss_stat", 0x20, "mm_rss_stat"),
                    ],
                ),
                ("mm_rss_stat", 32, &[("count", 0, "long")]),
                (
                    "file",
                    0x40,
                    &[("f_path", 0x10, "path"), ("f_inode", 0x30, "long")],
                ),
                ("inode", 0x40, &[("i_mode", 0, "long")]),
                ("path", 16, &[("dentry", 8, "long")]),
                (
                    "dentry",
                    0x80,
                    &[("d_parent", 0x18, "long"), ("d_name", 0x20, "qstr")],
                ),
                ("qstr", 16, &[("name", 8, "long")]),
                ("files_struct", 0x40, &[("fdt", 8, "long")]),
                (
                    "fdtable",
                    0x20,
                    &[
                        ("max_fds", 0, "long"),
                        ("fd", 8, "long"),
                        ("open_fds", 0x10, "long"),
                    ],
                ),
                (
                    "percpu_counter",
                    0x28,
                    &[("count", 8, "long"), ("counters", 0x20, "long")],
                ),
                (
                    "super_block",
                    0x100,
                    &[
                        ("s_list", 0, "long"),
                        ("s_type", 0x10, "long"),
                        ("s_id", 0x20, "long"),
                        ("s_fs_info", 0x40, "long"),
                    ],
                ),
                ("file_system_type", 0x40, &[("name", 0, "long")]),
                (
                    "ext4_sb_info",
                    0x100,
                    &[
                        ("s_es", 0, "long"),
                        ("s_cluster_bits", 8, "long"),
                        ("s_overhead", 0x10, "long"),
                        ("s_freeclusters_counter", 0x20, "percpu_counter"),
                        ("s_dirtyclusters_counter", 0x48, "percpu_counter"),
                        ("s_freeinodes_counter", 0x70, "percpu_counter"),
                        ("s_resv_clusters", 0x98, "long"),
                    ],
                ),
                ("pglist_data", 0x400, &[("node_zones", 0x10, "long")]),
                (
                    "zone",
                    0x80,
                    &[("_watermark", 0, "long"), ("watermark_boost", 0x20, "long")],
                ),
            ],
            &[
                ("NR_FREE_PAGES", 1),
                ("NR_INACTIVE_FILE", 2),
                ("NR_ACTIVE_FILE", 3),
                ("NR_SLAB_RECLAIMABLE_B", 5),
                ("NR_KERNEL_MISC_RECLAIMABLE", 6),
                ("WMARK_LOW", 1),
                ("__MAX_NR_ZONES", 2),
            ],
        )
    }

    /// A dump of two vCPUs: one process of two threads with resident memory, three open files
    /// and its output in `one.log`, and one ext4 file system on `vda5`.
    fn stop(dir: &Path) -> (std::path::PathBuf, String) {
        let mut m = vec![0u8; 0x10000];
        let put = |m: &mut Vec<u8>, a: u64, v: u64| {
            m[a as usize..a as usize + 8].copy_from_slice(&v.to_le_bytes())
        };
        let text = |m: &mut Vec<u8>, a: u64, s: &str| {
            m[a as usize..a as usize + s.len()].copy_from_slice(s.as_bytes())
        };
        let (it, t1, t2, sig, mm) = (0x2000u64, 0x3000u64, 0x3400u64, 0x4000u64, 0x5000u64);
        // init_task <-> the process on the list of tasks
        put(&mut m, it + 0x10, KM + t1 + 0x10);
        put(&mut m, it + 0x18, KM + t1 + 0x10);
        put(&mut m, t1 + 0x10, KM + it + 0x10);
        put(&mut m, t1 + 0x18, KM + it + 0x10);
        text(&mut m, it + 0x30, "swapper/0");
        for (t, tid) in [(t1, 100u64), (t2, 101)] {
            put(&mut m, t + 0x20, tid | (100 << 32));
            text(&mut m, t + 0x30, "server");
            put(&mut m, t + 0x40, 1);
            put(&mut m, t + 0x50, KM + mm);
            put(&mut m, t + 0x58, KM + sig);
            put(&mut m, t + 0x70, KM + 0x5800);
        }
        // the thread group: head -> t1 -> t2 -> head
        put(&mut m, sig + 0x10, KM + t1 + 0x60);
        put(&mut m, t1 + 0x60, KM + t2 + 0x60);
        put(&mut m, t2 + 0x60, KM + sig + 0x10);
        // rss_stat: file 10, anon 20, swap 7 (not resident), shmem 5 pages
        for (i, v) in [10u64, 20, 7, 5].iter().enumerate() {
            put(&mut m, mm + 0x20 + i as u64 * 8, *v);
        }
        // files -> fdt -> {max_fds 64, fd, open_fds 0b1011}; fd 1 -> /hydo/one.log
        put(&mut m, 0x5800 + 8, KM + 0x5900);
        put(&mut m, 0x5900, 64);
        put(&mut m, 0x5908, KM + 0x5a00);
        put(&mut m, 0x5910, KM + 0x5b00);
        put(&mut m, 0x5b00, 0b1011);
        put(&mut m, 0x5a08, KM + 0x5c00);
        put(&mut m, 0x5c18, KM + 0x5d00);
        put(&mut m, 0x5d18, KM + 0x5d80);
        put(&mut m, 0x5d28, KM + 0x5e00);
        text(&mut m, 0x5e00, "one.log");
        put(&mut m, 0x5d98, KM + 0x5e80);
        put(&mut m, 0x5da8, KM + 0x5e40);
        text(&mut m, 0x5e40, "hydo");
        put(&mut m, 0x5e98, KM + 0x5e80);
        put(&mut m, 0x5ea8, KM + 0x5f00);
        text(&mut m, 0x5f00, "/");
        // fd 1's inode is a regular file's, fd 3 (file 0x5f40) is a socket
        put(&mut m, 0x5c30, KM + 0x5fc0);
        put(&mut m, 0x5fc0, 0o100644);
        put(&mut m, 0x5a18, KM + 0x5f40);
        put(&mut m, 0x5f70, KM + 0x5f80);
        put(&mut m, 0x5f80, 0o140777);
        // per-CPU areas at +0 and +0x100
        put(&mut m, 0x6800, 0);
        put(&mut m, 0x6808, 0x100);
        // super_blocks -> one ext4 on vda5
        let (head, sb, sbi, es) = (0x8000u64, 0x8100u64, 0x8400u64, 0x8600u64);
        put(&mut m, head, KM + sb);
        put(&mut m, sb, KM + head);
        put(&mut m, sb + 0x10, KM + 0x8300);
        put(&mut m, 0x8300, KM + 0x8380);
        text(&mut m, 0x8380, "ext4");
        text(&mut m, sb + 0x20, "vda5");
        put(&mut m, sb + 0x40, KM + sbi);
        put(&mut m, sbi, KM + es);
        put(&mut m, sbi + 0x10, 40); // overhead
        put(&mut m, sbi + 0x20 + 8, 100); // free clusters, with deltas +5 and -3
        put(&mut m, sbi + 0x20 + 0x20, KM + 0x7000);
        put(&mut m, 0x7000, 5);
        put(&mut m, 0x7100, (-3i32) as u32 as u64);
        put(&mut m, sbi + 0x48 + 8, 2); // delayed clusters
        put(&mut m, sbi + 0x70 + 8, 200); // free inodes
                                          // the on-disk superblock: 256 inodes, 1000 blocks of 4 KiB, 50 reserved
        put(&mut m, es, 256 | (1000 << 32));
        put(&mut m, es + 8, 50);
        put(&mut m, es + 0x18, 2);
        // memory: 1000 pages; free 300, reserve 20; file 100 + 60; slab 40 + 0; two zones whose
        // low watermarks are 10 and 5 + a boost of 15
        let (zs, ns, node) = (0x9000u64, 0x9100u64, 0x9400u64);
        put(&mut m, 0x9300, 1000);
        put(&mut m, 0x9308, 20);
        put(&mut m, zs + 8, 300);
        put(&mut m, ns + 2 * 8, 100);
        put(&mut m, ns + 3 * 8, 60);
        put(&mut m, ns + 5 * 8, 40);
        put(&mut m, node + 0x10 + 8, 10);
        put(&mut m, node + 0x10 + 0x80 + 8, 5);
        put(&mut m, node + 0x10 + 0x80 + 0x20, 15);
        let dump = dir.join("res.dump");
        let hdr = format!(
            "HYDODUMP 1\n{{\"arch\":\"x86_64\",\"engine\":\"hvx\",\"vcpus\":[{{\"cs\":16}},{{\"cs\":16}}],\"ram\":[{{\"gpa\":0,\"len\":{},\"off\":4096}}]}}\n",
            m.len()
        );
        let mut f = hdr.into_bytes();
        f.resize(4096, 0);
        f.extend_from_slice(&m);
        std::fs::write(&dump, f).unwrap();
        let map = format!(
            "{:016x} D init_task\n{:016x} D init_top_pgt\n{:016x} D __per_cpu_offset\n{:016x} d super_blocks\n\
             {:016x} D _totalram_pages\n{:016x} D totalreserve_pages\n{:016x} D vm_zone_stat\n\
             {:016x} D vm_node_stat\n{:016x} D contig_page_data\n",
            KM + it,
            KM + 0x6000,
            KM + 0x6800,
            KM + head,
            KM + 0x9300,
            KM + 0x9308,
            KM + zs,
            KM + ns,
            KM + node
        );
        (dump, map)
    }

    #[test]
    fn a_stop_gives_each_process_and_each_ext4_file_system() {
        let d = std::env::temp_dir().join(format!("hydo-res-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let (dump, map) = stop(&d);
        let a = read(&dump, &map, Some(&layouts())).unwrap();
        assert_eq!(a.engine, "hvx");
        assert_eq!(
            a.procs,
            vec![Proc {
                pid: 100,
                ppid: None,
                comm: "server".into(),
                program: None,
                threads: 2,
                rss_kib: Some(35 * 4),
                open_files: Some(3),
                anon_kib: Some(20 * 4),
                sockets: Some(1),
                stdout: Some("/hydo/one.log".into()),
                service_env: None,
            }]
        );
        // df: 960 blocks of 4 KiB, 102 - 2 free, 50 of them reserved
        assert_eq!(
            a.fs,
            vec![Fs {
                dev: "vda5".into(),
                fstype: "ext4".into(),
                size_kib: 960 * 4,
                used_kib: 860 * 4,
                avail_kib: 50 * 4,
                inodes: 256,
                inodes_used: 56,
            }]
        );
        // free 300 - 20; file 160 - min(80, 30); slab 40 - min(20, 30)
        assert_eq!(
            a.mem,
            Some(MemUse {
                total_kib: 4000,
                available_kib: (280 + 130 + 20) * 4,
            })
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 537 (tentative number): a kernel with its BTF in its image (hvx's) gives the
    /// same account when the layouts of the first stop are kept for the next ones, and the next
    /// ones no longer read them from the stop's RAM.
    #[test]
    fn the_layouts_kept_from_the_first_stop_give_the_same_accounts() {
        let d = std::env::temp_dir().join(format!("hydo-res-keep-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let (dump, map) = stop(&d);
        let want = read(&dump, &map, Some(&layouts())).unwrap();
        let bytes = std::fs::read(&dump).unwrap();
        let head_len = bytes.iter().position(|&b| b == 0).unwrap();
        let mut ram = bytes[4096..].to_vec();
        let old_len = ram.len();
        // the layouts in the kernel's image, between __start_BTF and __stop_BTF
        let btf = layouts();
        let at = ram.len() as u64;
        ram.extend_from_slice(&btf);
        ram.resize(ram.len().div_ceil(4096) * 4096, 0);
        let head = String::from_utf8(bytes[..head_len].to_vec())
            .unwrap()
            .replace(
                &format!("\"len\":{old_len}"),
                &format!("\"len\":{}", ram.len()),
            );
        let map = format!(
            "{map}{:016x} D __start_BTF\n{:016x} D __stop_BTF\n",
            KM + at,
            KM + at + btf.len() as u64
        );
        let m = Dump::in_memory(head.as_bytes(), &ram).unwrap();
        assert_eq!(
            read_parsed(&m, &Parsed::new(&map, None).unwrap()).unwrap(),
            want
        );
        let mut p = Parsed::new(&map, None).unwrap();
        assert!(p.btf.is_none());
        assert_eq!(read_keeping(&m, &mut p).unwrap(), want);
        assert!(p.btf.is_some());
        // a next stop: the kept layouts are read, not the RAM's (here zeroed)
        let mut ram2 = ram.clone();
        ram2[at as usize..at as usize + btf.len()].fill(0);
        let m2 = Dump::in_memory(head.as_bytes(), &ram2).unwrap();
        assert!(read_parsed(&m2, &Parsed::new(&map, None).unwrap()).is_err());
        assert_eq!(read_keeping(&m2, &mut p).unwrap(), want);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 511 (tentative number): the account read from the RAM in memory, as the Mac
    /// engine reads it (`RESOURCES`), is the account read from the dump file, and it goes through
    /// JSON (the engine's answer file) unchanged.
    #[test]
    fn the_account_from_memory_is_the_account_from_the_file() {
        let d = std::env::temp_dir().join(format!("hydo-res-mem-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let (dump, map) = stop(&d);
        let file = read(&dump, &map, Some(&layouts())).unwrap();
        let bytes = std::fs::read(&dump).unwrap();
        let head_len = bytes.iter().position(|&b| b == 0).unwrap();
        let ram = &bytes[4096..];
        let m = Dump::in_memory(&bytes[..head_len], ram).unwrap();
        let mem = read_dump(&m, &map, Some(&layouts())).unwrap();
        assert_eq!(mem, file);
        assert!(!mem.procs.is_empty() && !mem.fs.is_empty() && mem.mem.is_some());
        let back: Account = serde_json::from_str(&serde_json::to_string(&mem).unwrap()).unwrap();
        assert_eq!(back, file);
        // a RAM of another length than the header's range is refused
        assert!(Dump::in_memory(&bytes[..head_len], &ram[..4096]).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
