//! The state of a stop as an engine wrote it (`DUMP`, the file format of `hydo_hvx::dump`), and
//! guest memory read through page tables: x86_64's four levels and arm64's three or four levels
//! with 4 KiB pages.

use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

pub const PAGE: u64 = 4096;

/// Guest-physical memory.
pub trait Phys {
    /// Fill `buf` from guest-physical `gpa`; false when a byte is outside guest RAM.
    fn read(&self, gpa: u64, buf: &mut [u8]) -> bool;
}

/// One vCPU's registers by the dump's names (`rip`, `cr3`, `cs`, ...).
#[derive(Clone, Debug, Default)]
pub struct Vcpu {
    pub regs: HashMap<String, u64>,
}

impl Vcpu {
    pub fn get(&self, k: &str) -> u64 {
        self.regs.get(k).copied().unwrap_or(0)
    }
}

/// A dump: its header and its RAM, read page by page from the file an engine wrote, or, in the
/// engine itself, straight from the guest RAM it maps ([`Dump::in_memory`]).
pub struct Dump<'a> {
    pub arch: String,
    pub engine: String,
    pub vcpus: Vec<Vcpu>,
    /// (gpa, len, file offset)
    ranges: Vec<(u64, u64, u64)>,
    src: Src<'a>,
}

/// Where a dump's RAM is.
enum Src<'a> {
    File {
        file: File,
        cache: RefCell<HashMap<u64, Box<[u8; PAGE as usize]>>>,
    },
    /// The guest RAM of the ranges, in the engine's own memory (Milestone 511, tentative
    /// number): nothing is written to a file and nothing is copied.
    Mem(&'a [u8]),
}

impl Dump<'static> {
    pub fn open(path: &Path) -> Result<Dump<'static>, String> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut head = vec![0u8; PAGE as usize];
        let n = file
            .read_at(&mut head, 0)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        head.truncate(n);
        Dump::from_header(
            &head,
            Src::File {
                file,
                cache: RefCell::new(HashMap::new()),
            },
        )
    }
}

impl<'a> Dump<'a> {
    /// Milestone 511 (tentative number): the dump an engine would write with the header `head`
    /// (the dump file's first lines), its RAM being `ram`. It reads as the file would: the same
    /// header, the same bytes at every guest-physical address. The ranges of RAM lie in `ram` as
    /// in the file after its first range's offset, and fill it: one range on the Mac engine, and
    /// on the KVM engine one range below the PCI hole and one above it (Milestone 534, tentative
    /// number).
    pub fn in_memory(head: &[u8], ram: &'a [u8]) -> Result<Dump<'a>, String> {
        let d = Dump::from_header(head, Src::Mem(ram))?;
        let fits = d.ranges.first().is_some_and(|&(_, _, off0)| {
            let mut next = off0;
            d.ranges.iter().all(|&(_, len, off)| {
                let ok = off >= next;
                next = off.saturating_add(len);
                ok
            }) && next - off0 == ram.len() as u64
        });
        if fits {
            Ok(d)
        } else {
            Err(format!(
                "a dump in memory has ranges of RAM that fill its {} bytes, not {:?}",
                ram.len(),
                d.ranges
            ))
        }
    }

    fn from_header(head: &[u8], src: Src<'a>) -> Result<Dump<'a>, String> {
        let text = String::from_utf8_lossy(head);
        let mut lines = text.lines();
        if lines.next() != Some("HYDODUMP 1") {
            return Err("not a dump of format 1 (the first line is not `HYDODUMP 1`)".into());
        }
        let v: Value = serde_json::from_str(lines.next().unwrap_or(""))
            .map_err(|e| format!("the dump's header: {e}"))?;
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let vcpus = v["vcpus"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|c| Vcpu {
                        regs: c
                            .as_object()
                            .map(|o| {
                                o.iter()
                                    .filter_map(|(k, x)| Some((k.clone(), x.as_u64()?)))
                                    .collect()
                            })
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let ranges = v["ram"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|r| {
                        Some((r["gpa"].as_u64()?, r["len"].as_u64()?, r["off"].as_u64()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Dump {
            arch: s("arch"),
            engine: s("engine"),
            vcpus,
            ranges,
            src,
        })
    }

    fn page(
        &self,
        file: &File,
        cache: &RefCell<HashMap<u64, Box<[u8; PAGE as usize]>>>,
        pfn: u64,
    ) -> Option<Box<[u8; PAGE as usize]>> {
        if let Some(p) = cache.borrow().get(&pfn) {
            return Some(p.clone());
        }
        let gpa = pfn * PAGE;
        let &(base, _, off) = self
            .ranges
            .iter()
            .find(|(b, l, _)| *b <= gpa && gpa < b + l)?;
        let mut buf = Box::new([0u8; PAGE as usize]);
        // a hole of the file reads as zeros
        let _ = file.read_at(&mut buf[..], off + gpa - base);
        let mut c = cache.borrow_mut();
        if c.len() > 65536 {
            c.clear();
        }
        c.insert(pfn, buf.clone());
        Some(buf)
    }
}

impl Phys for Dump<'_> {
    fn read(&self, gpa: u64, buf: &mut [u8]) -> bool {
        let (file, cache) = match &self.src {
            Src::File { file, cache } => (file, cache),
            Src::Mem(ram) => {
                // the ranges as Dump::in_memory laid them out in `ram`; a read stays in one
                let Some(&(_, _, off0)) = self.ranges.first() else {
                    return false;
                };
                let Some(end) = gpa.checked_add(buf.len() as u64) else {
                    return false;
                };
                let Some(&(base, _, off)) = self
                    .ranges
                    .iter()
                    .find(|&&(b, l, _)| b <= gpa && end <= b + l)
                else {
                    return false;
                };
                let o = (off - off0 + gpa - base) as usize;
                buf.copy_from_slice(&ram[o..o + buf.len()]);
                return true;
            }
        };
        let mut done = 0usize;
        while done < buf.len() {
            let a = gpa + done as u64;
            let Some(p) = self.page(file, cache, a / PAGE) else {
                return false;
            };
            let o = (a % PAGE) as usize;
            let n = (PAGE as usize - o).min(buf.len() - done);
            buf[done..done + n].copy_from_slice(&p[o..o + n]);
            done += n;
        }
        true
    }
}

/// Guest RAM in a vector (the tests' memory): gpa 0 is the first byte.
impl Phys for Vec<u8> {
    fn read(&self, gpa: u64, buf: &mut [u8]) -> bool {
        let Some(s) = self.get(gpa as usize..gpa as usize + buf.len()) else {
            return false;
        };
        buf.copy_from_slice(s);
        true
    }
}

/// The machine's page tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    /// arm64 with 4 KiB pages and `va_bits` bits of virtual address (`64 - TCR_EL1.T1SZ`): 39
    /// gives three levels of tables (the Mac engine's kernels), 48 four.
    Arm64 {
        va_bits: u32,
    },
}

impl Arch {
    /// The arm64 machine of a vCPU's `TCR_EL1` (its `T1SZ`, bits 16 to 21); 48 bits when the
    /// register reads 0.
    pub fn arm64_of_tcr(tcr: u64) -> Arch {
        let t1sz = ((tcr >> 16) & 0x3f) as u32;
        let va_bits = if (16..=39).contains(&t1sz) {
            64 - t1sz
        } else {
            48
        };
        Arch::Arm64 { va_bits }
    }
}

/// Translate a virtual address through the page tables whose top table is at `root`.
pub fn translate(m: &dyn Phys, arch: Arch, root: u64, va: u64) -> Option<u64> {
    match arch {
        Arch::X86_64 => walk_x86(m, root, va),
        Arch::Arm64 { va_bits } => walk_arm64(m, root, va, va_bits),
    }
}

fn rd64(m: &dyn Phys, gpa: u64) -> Option<u64> {
    let mut b = [0u8; 8];
    m.read(gpa, &mut b).then(|| u64::from_le_bytes(b))
}

/// x86_64, four levels: present bit 0, a large page by bit 7 at the second and third level.
fn walk_x86(m: &dyn Phys, root: u64, va: u64) -> Option<u64> {
    const ADDR: u64 = 0x000f_ffff_ffff_f000;
    let mut table = root & ADDR;
    for level in (1..=4u32).rev() {
        let shift = 12 + 9 * (level - 1);
        let e = rd64(m, table + ((va >> shift) & 511) * 8)?;
        if e & 1 == 0 {
            return None;
        }
        if level == 1 || (level <= 3 && e & 0x80 != 0) {
            let mask = (1u64 << shift) - 1;
            return Some((e & ADDR & !mask) | (va & mask));
        }
        table = e & ADDR;
    }
    None
}

/// arm64 with 4 KiB pages and `va_bits` bits of address: the walk starts at level 0 for 48 bits
/// and at level 1 for 39 (the first table then indexes what is left above the lower levels). A
/// descriptor's low two bits are 3 for a table or a page and 1 for a block (the first and second
/// level).
fn walk_arm64(m: &dyn Phys, root: u64, va: u64, va_bits: u32) -> Option<u64> {
    const ADDR: u64 = 0x0000_ffff_ffff_f000;
    let va_bits = va_bits.clamp(25, 48);
    let start = 4 - (va_bits - 12).div_ceil(9);
    let mut table = root & 0x0000_ffff_ffff_fffe & !0xfff;
    for level in start..4u32 {
        let shift = 39 - 9 * level;
        let width = if level == start { va_bits - shift } else { 9 };
        let e = rd64(m, table + ((va >> shift) & ((1u64 << width) - 1)) * 8)?;
        match (e & 3, level) {
            (3, 3) => return Some((e & ADDR) | (va & 0xfff)),
            (3, _) => table = e & ADDR,
            (1, 1) | (1, 2) => {
                let mask = (1u64 << shift) - 1;
                return Some((e & ADDR & !mask) | (va & mask));
            }
            _ => return None,
        }
    }
    None
}

/// A virtual address space: a translation from virtual addresses to guest-physical ones.
pub trait Space {
    fn phys(&self) -> &dyn Phys;
    fn gpa(&self, va: u64) -> Option<u64>;

    fn read(&self, va: u64, buf: &mut [u8]) -> bool {
        let mut done = 0usize;
        while done < buf.len() {
            let a = va.wrapping_add(done as u64);
            let Some(g) = self.gpa(a) else { return false };
            let n = ((PAGE - a % PAGE) as usize).min(buf.len() - done);
            if !self.phys().read(g, &mut buf[done..done + n]) {
                return false;
            }
            done += n;
        }
        true
    }
    fn u64(&self, va: u64) -> Option<u64> {
        let mut b = [0u8; 8];
        self.read(va, &mut b).then(|| u64::from_le_bytes(b))
    }
    fn u32(&self, va: u64) -> Option<u32> {
        let mut b = [0u8; 4];
        self.read(va, &mut b).then(|| u32::from_le_bytes(b))
    }
    fn bytes(&self, va: u64, n: usize) -> Option<Vec<u8>> {
        let mut b = vec![0u8; n];
        self.read(va, &mut b).then_some(b)
    }
    /// A NUL-ended string of at most `max` bytes.
    fn cstr(&self, va: u64, max: usize) -> Option<String> {
        let mut out = Vec::new();
        let mut a = va;
        while out.len() < max {
            let n = ((PAGE - a % PAGE) as usize).min(max - out.len()).min(256);
            let b = self.bytes(a, n)?;
            if let Some(z) = b.iter().position(|&c| c == 0) {
                out.extend_from_slice(&b[..z]);
                return Some(String::from_utf8_lossy(&out).into_owned());
            }
            out.extend_from_slice(&b);
            a += n as u64;
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }
}

/// A process's address space: its page tables.
pub struct Paged<'m> {
    pub m: &'m dyn Phys,
    pub arch: Arch,
    pub root: u64,
}

impl Space for Paged<'_> {
    fn phys(&self) -> &dyn Phys {
        self.m
    }
    fn gpa(&self, va: u64) -> Option<u64> {
        translate(self.m, self.arch, self.root, va)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A48: Arch = Arch::Arm64 { va_bits: 48 };

    /// Milestone 511 (tentative number): a dump in memory reads every byte as the dump file
    /// with the same header and RAM, a hole of the file and a read across pages included, and
    /// nothing outside its range.
    #[test]
    fn a_dump_in_memory_reads_as_its_file() {
        let base = 0x4000_0000u64;
        let mut ram = vec![0u8; 5 * PAGE as usize];
        for (i, b) in ram.iter_mut().enumerate() {
            // page 2 stays zero, a hole of the file
            if !(2 * PAGE as usize..3 * PAGE as usize).contains(&i) {
                *b = (i * 7 % 251) as u8;
            }
        }
        let head = format!(
            "HYDODUMP 1\n{{\"arch\":\"arm64\",\"engine\":\"hvm\",\"vcpus\":[{{\"pc\":5}}],\"ram\":[{{\"gpa\":{base},\"len\":{},\"off\":4096}}]}}\n",
            ram.len()
        );
        let dir = std::env::temp_dir().join(format!("hydo-mem-dump-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("x.dump");
        let mut f = head.clone().into_bytes();
        f.resize(PAGE as usize, 0);
        for (i, page) in ram.chunks(PAGE as usize).enumerate() {
            if i != 2 {
                f.extend_from_slice(page);
            } else {
                f.resize(f.len() + PAGE as usize, 0);
            }
        }
        std::fs::write(&p, f).unwrap();
        let file = Dump::open(&p).unwrap();
        let mem = Dump::in_memory(head.as_bytes(), &ram).unwrap();
        assert_eq!((mem.arch.as_str(), mem.engine.as_str()), ("arm64", "hvm"));
        assert_eq!(mem.vcpus[0].get("pc"), 5);
        for (at, len) in [
            (0u64, 8usize),
            (4090, 20),
            (2 * PAGE + 3, 9),
            (5 * PAGE - 8, 8),
        ] {
            let (mut a, mut b) = (vec![1u8; len], vec![2u8; len]);
            assert!(file.read(base + at, &mut a));
            assert!(mem.read(base + at, &mut b));
            assert_eq!(a, b, "at {at}");
            assert_eq!(&b[..], &ram[at as usize..at as usize + len]);
        }
        let mut b = [0u8; 8];
        assert!(!mem.read(base - 8, &mut b), "below RAM");
        assert!(!mem.read(base + 5 * PAGE - 4, &mut b), "across its end");
        assert!(!mem.read(u64::MAX - 3, &mut b), "past the address space");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Milestone 534 (tentative number): a dump in memory with two ranges of RAM, as the KVM
    /// engine's RAM below and above the PCI hole, reads every byte as its file, and nothing in
    /// the hole or across a range's end.
    #[test]
    fn a_dump_in_memory_of_two_ranges_reads_as_its_file() {
        let p = PAGE as usize;
        let hi = 0x1_0000_0000u64;
        let mut ram = vec![0u8; 5 * p];
        for (i, b) in ram.iter_mut().enumerate() {
            if !(p..2 * p).contains(&i) {
                *b = (i * 13 % 251) as u8;
            }
        }
        // 3 pages at gpa 0, 2 pages at 4 GiB; in the file at 4096 and 4096 + 3 pages
        let head = format!(
            "HYDODUMP 1\n{{\"arch\":\"x86_64\",\"engine\":\"kvm\",\"vcpus\":[{{\"rip\":1}}],\"ram\":[{{\"gpa\":0,\"len\":{},\"off\":4096}},{{\"gpa\":{hi},\"len\":{},\"off\":{}}}]}}\n",
            3 * p,
            2 * p,
            4096 + 3 * p
        );
        let dir = std::env::temp_dir().join(format!("hydo-mem-dump2-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("x.dump");
        let mut f = head.clone().into_bytes();
        f.resize(p, 0);
        f.extend_from_slice(&ram);
        std::fs::write(&path, f).unwrap();
        let file = Dump::open(&path).unwrap();
        let mem = Dump::in_memory(head.as_bytes(), &ram).unwrap();
        for (gpa, at, len) in [
            (0u64, 0usize, 8usize),
            (PAGE - 4, p - 4, 12),
            (3 * PAGE - 8, 3 * p - 8, 8),
            (hi, 3 * p, 16),
            (hi + 2 * PAGE - 8, 5 * p - 8, 8),
        ] {
            let (mut a, mut b) = (vec![1u8; len], vec![2u8; len]);
            assert!(file.read(gpa, &mut a), "file at {gpa:#x}");
            assert!(mem.read(gpa, &mut b), "memory at {gpa:#x}");
            assert_eq!(a, b, "at {gpa:#x}");
            assert_eq!(&b[..], &ram[at..at + len]);
        }
        let mut b = [0u8; 8];
        assert!(
            !mem.read(3 * PAGE - 4, &mut b),
            "across the first range's end"
        );
        assert!(!mem.read(4 * PAGE, &mut b), "in the hole");
        assert!(
            !mem.read(hi + 2 * PAGE - 4, &mut b),
            "across the last range's end"
        );
        // RAM that the ranges do not fill is refused
        assert!(Dump::in_memory(head.as_bytes(), &ram[..4 * p]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn put(m: &mut [u8], gpa: u64, v: u64) {
        m[gpa as usize..gpa as usize + 8].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn x86_64_four_levels_and_large_pages() {
        let mut m = vec![0u8; 0x40_0000];
        // tables at 0x1000 (PML4), 0x2000 (PDPT), 0x3000 (PD), 0x4000 (PT)
        let va = 0x0000_7f12_3456_7abcu64;
        put(&mut m, 0x1000 + ((va >> 39) & 511) * 8, 0x2000 | 1);
        put(&mut m, 0x2000 + ((va >> 30) & 511) * 8, 0x3000 | 1);
        put(&mut m, 0x3000 + ((va >> 21) & 511) * 8, 0x4000 | 1);
        put(
            &mut m,
            0x4000 + ((va >> 12) & 511) * 8,
            0x9000 | 1 | (1 << 63),
        );
        assert_eq!(translate(&m, Arch::X86_64, 0x1000, va), Some(0x9abc));
        // a 2 MiB page
        let vb = 0x0000_0000_4060_1234u64;
        put(&mut m, 0x1000 + ((vb >> 39) & 511) * 8, 0x5000 | 1);
        put(&mut m, 0x5000 + ((vb >> 30) & 511) * 8, 0x6000 | 1);
        put(&mut m, 0x6000 + ((vb >> 21) & 511) * 8, 0x20_0000 | 0x81);
        assert_eq!(translate(&m, Arch::X86_64, 0x1000, vb), Some(0x20_1234));
        // not present
        assert_eq!(translate(&m, Arch::X86_64, 0x1000, 0x1234), None);
        m[0x9abc] = 7;
        let p = Paged {
            m: &m,
            arch: Arch::X86_64,
            root: 0x1000,
        };
        assert_eq!(p.u32(va), Some(7));
    }

    #[test]
    fn arm64_tables_pages_and_blocks() {
        let mut m = vec![0u8; 0x40_0000];
        let va = 0x0000_ffff_8123_4560u64;
        put(&mut m, 0x1000 + ((va >> 39) & 511) * 8, 0x2000 | 3);
        put(&mut m, 0x2000 + ((va >> 30) & 511) * 8, 0x3000 | 3);
        put(&mut m, 0x3000 + ((va >> 21) & 511) * 8, 0x4000 | 3);
        put(
            &mut m,
            0x4000 + ((va >> 12) & 511) * 8,
            0x7000 | 3 | (1 << 10),
        );
        // the root's ASID bits are ignored
        assert_eq!(translate(&m, A48, 0x0005_0000_0000_1000, va), Some(0x7560));
        // a 2 MiB block at the second level
        let vb = 0x0000_0000_4030_0010u64;
        put(&mut m, 0x1000 + ((vb >> 39) & 511) * 8, 0x5000 | 3);
        put(&mut m, 0x5000 + ((vb >> 30) & 511) * 8, 0x6000 | 3);
        put(&mut m, 0x6000 + ((vb >> 21) & 511) * 8, 0x20_0000 | 1);
        assert_eq!(translate(&m, A48, 0x1000, vb), Some(0x30_0010));
        // an invalid descriptor
        assert_eq!(translate(&m, A48, 0x1000, 0x10), None);
    }

    #[test]
    fn arm64_three_levels_of_a_39_bit_kernel() {
        // the Mac engine's kernels: TCR_EL1.T1SZ = 25, so 39 bits and three levels
        let a = Arch::arm64_of_tcr(25 << 16 | 25);
        assert_eq!(a, Arch::Arm64 { va_bits: 39 });
        assert_eq!(Arch::arm64_of_tcr(0), A48);
        let mut m = vec![0u8; 0x40_0000];
        // a kernel address of the linear map and a user address
        let va = 0xffff_ff80_0123_4560u64;
        put(&mut m, 0x1000 + ((va >> 30) & 511) * 8, 0x2000 | 3);
        put(&mut m, 0x2000 + ((va >> 21) & 511) * 8, 0x3000 | 3);
        put(&mut m, 0x3000 + ((va >> 12) & 511) * 8, 0x9000 | 3);
        assert_eq!(translate(&m, a, 0x1000, va), Some(0x9560));
        let vu = 0x0000_0055_5555_1008u64;
        put(&mut m, 0x5000 + ((vu >> 30) & 511) * 8, 0x6000 | 3);
        put(&mut m, 0x6000 + ((vu >> 21) & 511) * 8, 0x20_0000 | 1);
        assert_eq!(translate(&m, a, 0x5000, vu), Some(0x35_1008));
    }

    #[test]
    fn a_dump_reads_its_ranges_and_holes() {
        let dir = std::env::temp_dir().join(format!("hydo-dump-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("d");
        let head = "HYDODUMP 1\n{\"arch\":\"x86_64\",\"engine\":\"hvx\",\"vcpus\":[{\"rip\":5,\"cr3\":4096}],\"ram\":[{\"gpa\":0,\"len\":8192,\"off\":4096},{\"gpa\":4294967296,\"len\":4096,\"off\":12288}]}\n";
        let mut f = vec![0u8; 16384];
        f[..head.len()].copy_from_slice(head.as_bytes());
        f[4096 + 4100] = 0xaa;
        f[12288 + 1] = 0xbb;
        std::fs::write(&p, &f).unwrap();
        let d = Dump::open(&p).unwrap();
        assert_eq!(d.arch, "x86_64");
        assert_eq!(d.vcpus[0].get("cr3"), 4096);
        let mut b = [0u8; 2];
        assert!(d.read(4099, &mut b));
        assert_eq!(b, [0, 0xaa]);
        assert!(d.read(1 << 32, &mut b));
        assert_eq!(b, [0, 0xbb]);
        assert!(!d.read(8192, &mut b));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
