//! `DUMP <path>` (docs/design/inspect-stacks.md): the state of a stop for `hydo inspect stacks`,
//! written to a file in the format of the hvx engine's dump (`hydo_hvx::dump`), which
//! `hydo_contracts::stacks::mem::Dump` reads:
//!
//! ```text
//! HYDODUMP 1\n
//! {"arch":"x86_64","engine":"kvm","vcpus":[{"rip":...,"cr3":...},...],"ram":[{"gpa":0,"len":...,"off":4096}]}\n
//! (zero bytes up to the first range's offset)
//! the guest's RAM, range after range, each at its offset; a page of zeros is a hole of the file
//! ```
//!
//! It only reads: each vCPU's registers (`KVM_GET_REGS`, `KVM_GET_SREGS`) and the guest RAM this
//! process maps. The guest, its clock and the run's stops stay as they were. A read of a page
//! that the guest never touched maps the zero page, whose bytes the fingerprint hashes as before
//! (`crate::mem::Mem::tree_hash` hashes a page by its bytes), so nothing of it reaches a
//! fingerprint.

use crate::abi::{kvm_regs, kvm_sregs};
use crate::layout::ram_blocks;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;

/// The page size of the holes: a page of zeros is not written.
const PAGE: usize = 4096;

/// One vCPU's registers as the dump's JSON names them (the keys of hvx's dump; `exits` is the
/// engine's clock where hvx writes its `icount`).
pub fn vcpu_json(r: &kvm_regs, sr: &kvm_sregs, exits: u64) -> String {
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
        ("exits", exits),
    ];
    let body: Vec<String> = pairs.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
    format!("{{{}}}", body.join(","))
}

/// The dump's header for guest RAM of `len` bytes (laid out by [`ram_blocks`]) and the vCPUs
/// `cpus`; with each block's (offset in RAM, length, offset in the file), and the file's length.
/// A block's file offset is [`PAGE`] past its offset in RAM.
#[allow(clippy::type_complexity)]
fn header(len: u64, cpus: &[String]) -> Result<(String, Vec<(u64, u64, u64)>, u64), String> {
    let mut off = PAGE as u64;
    let mut ranges = Vec::new();
    let mut place = Vec::new();
    for (gpa, at, len) in ram_blocks(len) {
        ranges.push(format!("{{\"gpa\":{gpa},\"len\":{len},\"off\":{off}}}"));
        place.push((at, len, off));
        off += len.div_ceil(PAGE as u64) * PAGE as u64;
    }
    let head = format!(
        "HYDODUMP 1\n{{\"arch\":\"x86_64\",\"engine\":\"kvm\",\"vcpus\":[{}],\"ram\":[{}]}}\n",
        cpus.join(","),
        ranges.join(",")
    );
    if head.len() > PAGE {
        return Err(format!("a header of {} bytes", head.len()));
    }
    Ok((head, place, off))
}

/// Milestone 534 (tentative number): the resource account of the stop of guest RAM `ram` and the
/// vCPUs `cpus`, read from the RAM in this process with the guest kernel's `System.map` and BTF
/// (`kernel`, parsed once per engine) and written to `path` as JSON; the file's length. It reads
/// the bytes that [`write`] would write, at the same guest-physical addresses, so the account is
/// the one the host reads from the dump file (the Mac engine's `RESOURCES` of Milestone 511).
/// Nothing is written but the account. It reads only the pages that the account's walk through
/// the kernel's structures reaches; a page the guest never touched reads as zeros, as in the file.
pub fn resources(
    ram: &[u8],
    cpus: &[String],
    kernel: &hydo_contracts::stacks::Parsed,
    path: &str,
) -> Result<u64, String> {
    let (head, _, _) = header(ram.len() as u64, cpus)?;
    let d = hydo_contracts::stacks::mem::Dump::in_memory(head.as_bytes(), ram)?;
    let a = hydo_contracts::stacks::resources::read_parsed(&d, kernel)?;
    let text = serde_json::to_string(&a).map_err(|e| format!("the account: {e}"))?;
    std::fs::write(path, &text).map_err(|e| format!("{path}: {e}"))?;
    Ok(text.len() as u64)
}

/// Write the dump of guest RAM `ram` (the engine's buffer, laid out by [`ram_blocks`]) and of the
/// vCPUs `cpus` (vCPU 0 first, as JSON objects of [`vcpu_json`]) to `path`; the file's length.
pub fn write(ram: &[u8], cpus: &[String], path: &str) -> Result<u64, String> {
    write_some(ram, cpus, path, &|_| true)
}

/// [`write`], reading only the pages of `ram` for which `maybe(k)` is true (by page number in
/// `ram`): the engine knows the others hold zeros, and a read of a page the guest never touched
/// would give it memory. Runs of nonzero pages are written with one call each (Milestone 472,
/// tentative number: a page a call made Vaultwarden's dumps take about 0.5 s each on KVM).
pub fn write_some(
    ram: &[u8],
    cpus: &[String],
    path: &str,
    maybe: &dyn Fn(usize) -> bool,
) -> Result<u64, String> {
    let (head, place, off) = header(ram.len() as u64, cpus).map_err(|e| format!("{path}: {e}"))?;
    let mut f = File::create(path).map_err(|e| format!("{path}: {e}"))?;
    f.write_all(head.as_bytes())
        .map_err(|e| format!("{path}: {e}"))?;
    for (at, len, foff) in place {
        let first = at as usize / PAGE;
        let src = &ram[at as usize..(at + len) as usize];
        // the run of nonzero pages being gathered: (its first page, its pages)
        let mut run: Option<(usize, usize)> = None;
        let n = src.len().div_ceil(PAGE);
        for i in 0..=n {
            let nonzero = i < n && maybe(first + i) && {
                let page = &src[i * PAGE..((i + 1) * PAGE).min(src.len())];
                !is_zero(page)
            };
            match (nonzero, run) {
                (true, None) => run = Some((i, 1)),
                (true, Some((s, k))) => run = Some((s, k + 1)),
                (false, Some((s, k))) => {
                    let bytes = &src[s * PAGE..((s + k) * PAGE).min(src.len())];
                    f.write_all_at(bytes, foff + (s * PAGE) as u64)
                        .map_err(|e| format!("{path}: {e}"))?;
                    run = None;
                }
                (false, None) => {}
            }
        }
    }
    f.set_len(off).map_err(|e| format!("{path}: {e}"))?;
    Ok(off)
}

/// Whether `b` holds only zero bytes, compared a word at a time.
fn is_zero(b: &[u8]) -> bool {
    let words = b.chunks_exact(8);
    let tail = words.remainder();
    words
        .map(|c| u64::from_ne_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]))
        .all(|w| w == 0)
        && tail.iter().all(|&x| x == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_contracts::stacks::mem::{Dump, Phys};

    #[test]
    fn the_stacks_reader_reads_a_kvm_dump() {
        let d = std::env::temp_dir().join(format!("hydo-kvm-dump-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("x.dump");
        let mut ram = vec![0u8; 4 * PAGE];
        ram[PAGE + 5] = 7;
        let r = kvm_regs {
            rip: 0xffff_ffff_8100_0000,
            rsp: 0x1000,
            ..kvm_regs::default()
        };
        let mut s = kvm_sregs {
            cr3: 0x5000,
            ..kvm_sregs::default()
        };
        s.cs.selector = 0x33;
        let cpus = vec![vcpu_json(&r, &s, 42), vcpu_json(&r, &s, 42)];
        let n = write(&ram, &cpus, p.to_str().unwrap()).unwrap();
        assert_eq!(n, (PAGE + 4 * PAGE) as u64);
        let dump = Dump::open(&p).unwrap();
        assert_eq!(
            (dump.arch.as_str(), dump.engine.as_str()),
            ("x86_64", "kvm")
        );
        assert_eq!(dump.vcpus.len(), 2);
        let c = &dump.vcpus[0];
        assert_eq!(c.get("rip"), 0xffff_ffff_8100_0000);
        assert_eq!(
            (c.get("cr3"), c.get("cs"), c.get("rsp")),
            (0x5000, 0x33, 0x1000)
        );
        assert_eq!(c.get("exits"), 42);
        let mut b = [0u8; 8];
        assert!(dump.read(PAGE as u64, &mut b));
        assert_eq!(b, [0, 0, 0, 0, 0, 7, 0, 0]);
        assert!(!dump.read(4 * PAGE as u64, &mut b), "past guest RAM");
        // a page of zeros is a hole of the file
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            assert!(std::fs::metadata(&p).unwrap().blocks() * 512 < n);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 472 (tentative number): runs of pages written with one call each, and the pages
    /// the engine says are zero not read, give the file the one-page writes gave.
    #[test]
    fn runs_of_pages_give_the_same_file() {
        let d = std::env::temp_dir().join(format!("hydo-kvm-dump-runs-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let mut ram = vec![0u8; 12 * PAGE];
        for (k, v) in [(0, 1u8), (1, 2), (2, 3), (5, 4), (6, 5), (11, 6)] {
            ram[k * PAGE + 7] = v;
        }
        let cpus = vec![vcpu_json(&kvm_regs::default(), &kvm_sregs::default(), 1)];
        let (a, b) = (d.join("a.dump"), d.join("b.dump"));
        // the old form: one write a nonzero page
        let mut f = File::create(&a).unwrap();
        let head = format!(
            "HYDODUMP 1\n{{\"arch\":\"x86_64\",\"engine\":\"kvm\",\"vcpus\":[{}],\"ram\":[{{\"gpa\":0,\"len\":{},\"off\":{PAGE}}}]}}\n",
            cpus[0],
            ram.len()
        );
        f.write_all(head.as_bytes()).unwrap();
        for (i, page) in ram.chunks(PAGE).enumerate() {
            if page.iter().any(|&x| x != 0) {
                f.write_all_at(page, (PAGE + i * PAGE) as u64).unwrap();
            }
        }
        f.set_len((PAGE + ram.len()) as u64).unwrap();
        drop(f);
        // the engine knows page 3 and 4 and 7 to 10 are zero: they are not read
        let maybe = |k: usize| !matches!(k, 3 | 4 | 7..=10);
        let n = write_some(&ram, &cpus, b.to_str().unwrap(), &maybe).unwrap();
        assert_eq!(n, (PAGE + ram.len()) as u64);
        assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        assert!(is_zero(&[0; 13]) && !is_zero(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 534 (tentative number): the dump in memory that `RESOURCES` reads has the
    /// file's header and reads the file's bytes, and every block of RAM lies in the file one page
    /// past its place in RAM (the layout `Dump::in_memory` reads), also with RAM above the hole.
    #[test]
    fn the_dump_in_memory_reads_as_the_file() {
        let d = std::env::temp_dir().join(format!("hydo-kvm-dump-mem-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("x.dump");
        let mut ram = vec![0u8; 6 * PAGE];
        for (i, b) in ram.iter_mut().enumerate() {
            if !(2 * PAGE..3 * PAGE).contains(&i) {
                *b = (i * 11 % 253) as u8;
            }
        }
        let cpus = vec![vcpu_json(&kvm_regs::default(), &kvm_sregs::default(), 9)];
        write(&ram, &cpus, p.to_str().unwrap()).unwrap();
        let file = Dump::open(&p).unwrap();
        let (head, _, _) = header(ram.len() as u64, &cpus).unwrap();
        let mem = Dump::in_memory(head.as_bytes(), &ram).unwrap();
        assert_eq!(mem.vcpus[0].get("exits"), 9);
        for (at, len) in [
            (0u64, 8usize),
            (PAGE as u64 - 3, 9),
            (2 * PAGE as u64, 16),
            (6 * PAGE as u64 - 8, 8),
        ] {
            let (mut a, mut b) = (vec![1u8; len], vec![2u8; len]);
            assert!(file.read(at, &mut a) && mem.read(at, &mut b), "at {at}");
            assert_eq!(a, b, "at {at}");
        }
        let big = crate::layout::RAM_LOW_TOP + 64 * PAGE as u64;
        let (_, place, end) = header(big, &cpus).unwrap();
        assert_eq!(place.len(), 2);
        for (at, _, off) in &place {
            assert_eq!(*off, at + PAGE as u64);
        }
        assert_eq!(end, big + PAGE as u64);
        let _ = std::fs::remove_dir_all(&d);
    }
}
