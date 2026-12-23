//! `DUMP <path>` (Milestone 383, docs/design/inspect-stacks.md): the state of a stop for `hydo
//! inspect stacks`, written to a file. The file is the format `hydo_stacks::dump` reads:
//!
//! ```text
//! HYDODUMP 1\n
//! {"arch":"x86_64","engine":"hvx","vcpus":[{"rip":...,"cr3":...},...],"ram":[{"gpa":0,"len":...,"off":4096}]}\n
//! (zero bytes up to the first range's offset)
//! the guest's RAM, range after range, each at its offset; a page of zeros is a hole of the file
//! ```
//!
//! It only reads: the vCPUs' registers (`HVX_GET_SNAPSHOT`, which copies them) and the guest RAM
//! this process maps. The guest, its clock and the run's stops stay as they were, and nothing of
//! it reaches a fingerprint.

use crate::abi::hvx_snapshot;
use crate::boot::{RAM_HIGH_BASE, RAM_LOW_MAX};
use crate::vm::Vm;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;

/// The page size of the holes: a page of zeros is not written.
const PAGE: usize = 4096;

/// One vCPU's registers as the dump's JSON names them.
fn vcpu_json(s: &hvx_snapshot) -> String {
    let r = &s.regs;
    let sr = &s.sregs;
    let pairs: [(&str, u64); 26] = [
        ("rax", r.rax),
        ("rbx", r.rbx),
        ("rcx", r.rcx),
        ("rdx", r.rdx),
        ("rsi", r.rsi),
        ("rdi", r.rdi),
        ("rbp", r.rbp),
        ("rsp", r.rsp),
        ("r8", r.r8),
        ("r9", r.r9),
        ("r10", r.r10),
        ("r11", r.r11),
        ("r12", r.r12),
        ("r13", r.r13),
        ("r14", r.r14),
        ("r15", r.r15),
        ("rip", r.rip),
        ("rflags", r.rflags),
        ("cr0", sr.cr0),
        ("cr3", sr.cr3),
        ("cr4", sr.cr4),
        ("efer", sr.efer),
        ("cs", sr.cs.selector as u64),
        ("fs_base", sr.fs.base),
        ("gs_base", sr.gs.base),
        ("icount", s.icount),
    ];
    let body: Vec<String> = pairs.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
    format!("{{{}}}", body.join(","))
}

/// The guest-physical ranges of a VM with `size` bytes of RAM, and where each starts in
/// [`Vm::mem`]: the low block from 0, and above [`RAM_LOW_MAX`] the high block from
/// [`RAM_HIGH_BASE`] (Milestone 179).
pub fn ranges(size: u64) -> Vec<(u64, u64, u64)> {
    let low = size.min(RAM_LOW_MAX);
    let mut v = vec![(0, low, 0)];
    if size > low {
        v.push((RAM_HIGH_BASE, size - low, low));
    }
    v
}

/// The vCPUs' registers of `vm` (with `vcpus` vCPUs) as the dump's JSON names them, vCPU 0
/// first.
fn cpus_json(vm: &Vm, vcpus: u32) -> Result<Vec<String>, String> {
    let mut cpus = Vec::new();
    let n = vcpus.max(1);
    for i in 0..n {
        if n > 1 {
            vm.set_vcpu(i)
                .map_err(|e| format!("HVX_SET_VCPU {i}: {e}"))?;
        }
        // SAFETY: hvx_snapshot is plain old data; the ioctl fills it
        let mut s: hvx_snapshot = unsafe { std::mem::zeroed() };
        let r = vm.get_snapshot(&mut s);
        if n > 1 {
            let _ = vm.set_vcpu(0);
        }
        r.map_err(|e| format!("HVX_GET_SNAPSHOT {i}: {e}"))?;
        cpus.push(vcpu_json(&s));
    }
    Ok(cpus)
}

/// A dump's header: its text, each range as (where it starts in [`Vm::mem`], its length, its
/// offset in the file), and the file's length.
type Header = (String, Vec<(u64, u64, u64)>, u64);

/// The dump's [`Header`] for guest RAM of `size` bytes and the vCPUs `cpus`.
fn header(cpus: &[String], size: u64) -> Result<Header, String> {
    let rs = ranges(size);
    // the header, then each range at a page-aligned offset
    let mut off = PAGE as u64;
    let mut ram = Vec::new();
    let mut place = Vec::new();
    for &(gpa, len, at) in &rs {
        ram.push(format!("{{\"gpa\":{gpa},\"len\":{len},\"off\":{off}}}"));
        place.push((at, len, off));
        off += len.div_ceil(PAGE as u64) * PAGE as u64;
    }
    let head = format!(
        "HYDODUMP 1\n{{\"arch\":\"x86_64\",\"engine\":\"hvx\",\"vcpus\":[{}],\"ram\":[{}]}}\n",
        cpus.join(","),
        ram.join(",")
    );
    if head.len() > PAGE {
        return Err(format!("a header of {} bytes", head.len()));
    }
    Ok((head, place, off))
}

/// Write the dump of `vm` (with `vcpus` vCPUs) to `path`; the file's length.
pub fn write(vm: &Vm, vcpus: u32, path: &str) -> Result<u64, String> {
    write_ram(vm.mem(), &cpus_json(vm, vcpus)?, path)
}

/// [`write`] of guest RAM `mem` and the vCPUs `cpus`.
fn write_ram(mem: &[u8], cpus: &[String], path: &str) -> Result<u64, String> {
    let (head, place, off) = header(cpus, mem.len() as u64).map_err(|e| format!("{path}: {e}"))?;
    let mut f = File::create(path).map_err(|e| format!("{path}: {e}"))?;
    f.write_all(head.as_bytes())
        .map_err(|e| format!("{path}: {e}"))?;
    for (at, len, foff) in place {
        let src = &mem[at as usize..(at + len) as usize];
        for (i, page) in src.chunks(PAGE).enumerate() {
            if page.iter().all(|&b| b == 0) {
                continue;
            }
            f.write_all_at(page, foff + (i * PAGE) as u64)
                .map_err(|e| format!("{path}: {e}"))?;
        }
    }
    f.set_len(off).map_err(|e| format!("{path}: {e}"))?;
    Ok(off)
}

/// `RESOURCES <path>` (Milestone 537, tentative number; the Mac engine's of Milestone 511): the
/// resource account of this stop, read from the guest RAM this process maps with the guest
/// kernel's `System.map` and BTF (`kernel`, parsed once per engine), and written to `path` as JSON; the
/// file's length. It reads the bytes and the header that [`write`] would write, so the account
/// is the one the host reads from the dump's file, without the write of guest RAM to a file and
/// the host's read of it. It only reads, as the dump does. Guest RAM above [`RAM_LOW_MAX`] is in
/// two ranges, read in place too (Milestone 539, tentative number).
pub fn resources(
    vm: &Vm,
    vcpus: u32,
    kernel: &mut hydo_contracts::stacks::Parsed,
    path: &str,
) -> Result<u64, String> {
    let mem = vm.mem();
    let cpus = cpus_json(vm, vcpus)?;
    let d = in_memory(mem, &cpus)?;
    let a = hydo_contracts::stacks::resources::read_keeping(&d, kernel)?;
    let text = serde_json::to_string(&a).map_err(|e| format!("the account: {e}"))?;
    std::fs::write(path, &text).map_err(|e| format!("{path}: {e}"))?;
    Ok(text.len() as u64)
}

/// The dump of guest RAM `mem` and the vCPUs `cpus` as [`write_ram`] would write it, read in
/// memory: the header is [`write_ram`]'s. Guest RAM of more than [`RAM_LOW_MAX`] has two ranges,
/// the low block and the high block above the MMIO hole. They lie in [`Vm::mem`] one after the
/// other, as in the file after its first range's offset, so `Dump::in_memory` reads both from
/// `mem` (Milestone 539, tentative number; Milestone 537 took `DUMP`s for them).
fn in_memory<'a>(
    mem: &'a [u8],
    cpus: &[String],
) -> Result<hydo_contracts::stacks::mem::Dump<'a>, String> {
    let (head, _, _) = header(cpus, mem.len() as u64)?;
    hydo_contracts::stacks::mem::Dump::in_memory(head.as_bytes(), mem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_contracts::stacks::mem::{Dump, Phys};

    /// Milestone 537 (tentative number): the dump that `RESOURCES` reads in memory has the
    /// header, the vCPUs and the bytes of the dump's file that the host reads after a `DUMP`.
    #[test]
    fn the_dump_in_memory_reads_as_the_dumps_file() {
        let p = PAGE as u64;
        let mut ram = vec![0u8; 6 * PAGE];
        for (i, b) in ram.iter_mut().enumerate() {
            // page 3 stays zero, a hole of the file
            if !(3 * PAGE..4 * PAGE).contains(&i) {
                *b = (i * 13 % 251) as u8;
            }
        }
        let cpus = vec!["{\"rip\":7,\"cr3\":4096}".to_string()];
        let dir = std::env::temp_dir().join(format!("hydo-hvx-dump-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("x.dump");
        let len = write_ram(&ram, &cpus, f.to_str().unwrap()).unwrap();
        assert_eq!(len, 7 * p);
        let file = Dump::open(&f).unwrap();
        let mem = in_memory(&ram, &cpus).unwrap();
        assert_eq!((mem.arch.as_str(), mem.engine.as_str()), ("x86_64", "hvx"));
        assert_eq!(
            (file.arch.as_str(), file.engine.as_str()),
            ("x86_64", "hvx")
        );
        assert_eq!(mem.vcpus[0].get("rip"), 7);
        assert_eq!(file.vcpus[0].get("cr3"), 4096);
        for (at, n) in [(0u64, 8usize), (p - 3, 11), (3 * p + 5, 9), (6 * p - 8, 8)] {
            let (mut a, mut b) = (vec![1u8; n], vec![2u8; n]);
            assert!(file.read(at, &mut a));
            assert!(mem.read(at, &mut b));
            assert_eq!(a, b, "at {at}");
            assert_eq!(&b[..], &ram[at as usize..at as usize + n]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 539 (tentative number): guest RAM of more than 3 GiB, in two ranges, reads in
    /// memory as in the dump's file: guest-physical `RAM_HIGH_BASE + x` from byte
    /// `RAM_LOW_MAX + x` of the RAM, and nothing in the MMIO hole between them.
    #[test]
    fn guest_ram_in_two_ranges_reads_as_the_dumps_file() {
        let size = RAM_LOW_MAX as usize + 4 * PAGE;
        // SAFETY: an anonymous private mapping that nothing else uses; its untouched pages cost
        // nothing and read as zeros
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        assert_ne!(p, libc::MAP_FAILED);
        // SAFETY: mapped with `size` bytes until the munmap below
        let ram = unsafe { std::slice::from_raw_parts_mut(p as *mut u8, size) };
        let low = RAM_LOW_MAX as usize;
        let marks: [(usize, u8); 5] = [
            (0, 1),
            (low - 8, 2),
            (low, 3),
            (low + PAGE + 5, 4),
            (size - 8, 5),
        ];
        for (at, v) in marks {
            ram[at..at + 8].fill(v);
        }
        let cpus = vec!["{\"rip\":7,\"cr3\":4096}".to_string()];
        let (_, place, off) = header(&cpus, size as u64).unwrap();
        // the high block lies in the file right after the low one, one page past its place in RAM
        assert_eq!(
            place,
            vec![
                (0, RAM_LOW_MAX, PAGE as u64),
                (RAM_LOW_MAX, 4 * PAGE as u64, RAM_LOW_MAX + PAGE as u64)
            ]
        );
        assert_eq!(off, size as u64 + PAGE as u64);
        let mem = in_memory(ram, &cpus).unwrap();
        for (gpa, at) in [
            (0u64, 0usize),
            (RAM_LOW_MAX - 8, low - 8),
            (RAM_HIGH_BASE, low),
            (RAM_HIGH_BASE + PAGE as u64 + 5, low + PAGE + 5),
            (RAM_HIGH_BASE + 4 * PAGE as u64 - 8, size - 8),
        ] {
            let mut b = [0u8; 8];
            assert!(mem.read(gpa, &mut b), "at {gpa:#x}");
            assert_eq!(&b[..], &ram[at..at + 8], "at {gpa:#x}");
        }
        let mut b = [0u8; 8];
        assert!(!mem.read(RAM_LOW_MAX, &mut b), "in the MMIO hole");
        assert!(
            !mem.read(RAM_LOW_MAX - 4, &mut b),
            "across the low block's end"
        );
        assert!(
            !mem.read(RAM_HIGH_BASE + 4 * PAGE as u64 - 4, &mut b),
            "across the high block's end"
        );
        // SAFETY: the mapping above; `ram` and `mem` are not used after this
        unsafe { libc::munmap(p, size) };
    }

    #[test]
    fn ranges_follow_the_e820_map() {
        assert_eq!(ranges(1 << 30), vec![(0, 1 << 30, 0)]);
        assert_eq!(
            ranges(4 << 30),
            vec![
                (0, RAM_LOW_MAX, 0),
                (RAM_HIGH_BASE, (4 << 30) - RAM_LOW_MAX, RAM_LOW_MAX)
            ]
        );
    }
}
