//! Guest RAM and the images snapshots share. With `crate::sys` the only `unsafe` code of the
//! crate.
//!
//! Guest RAM ([`Mem`]) starts as a private anonymous mapping (zeroed). A [`RamBase`] is a full
//! RAM image in a sealed memory file (Linux `memfd`; elsewhere, for the tests, a copy in memory):
//! guest RAM can be mapped from it privately ([`Mem::map_base`]), so that its pages read the base
//! until something writes them (the guest through KVM, or the engine's devices) and only the
//! written pages take memory of their own (the kernel copies a page at its first write). Which
//! pages those are is read from the kernel's page map ([`Mem::private_pages`]: a page present
//! and not the file's, or swapped out), so a snapshot copies only them, and restoring a snapshot
//! maps its base again (dropping every page of the run at once) and writes its pages back. The
//! base is never written after it is made; a page the page map does not list holds exactly the
//! base's bytes. Where the page map cannot be read, every page is compared with the base instead
//! (the same answer, slower).

use std::sync::Arc;

use crate::portable::Rules;

/// The page size the images are kept in.
pub const PAGE: usize = 4096;

/// A private mapping of `len` bytes: anonymous, or of a [`RamBase`].
pub struct Mem {
    p: *mut u8,
    len: usize,
}

// SAFETY: the mapping is plain memory owned by this value; it moves with its owner
unsafe impl Send for Mem {}

fn mmap(len: usize, prot: i32, flags: i32, fd: i32, at: *mut u8) -> std::io::Result<*mut u8> {
    // SAFETY: a fresh mapping (or one replacing `at..at+len`, owned by the caller, with
    // MAP_FIXED); the caller owns the result
    let p = unsafe { libc::mmap(at.cast(), len, prot, flags, fd, 0) };
    if p == libc::MAP_FAILED {
        return Err(std::io::Error::last_os_error());
    }
    Ok(p.cast())
}

impl Mem {
    pub fn anon(len: usize) -> std::io::Result<Mem> {
        let p = mmap(
            len,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_ANONYMOUS | libc::MAP_PRIVATE,
            -1,
            std::ptr::null_mut(),
        )?;
        Ok(Mem { p, len })
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn ptr(&self) -> *mut u8 {
        self.p
    }
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping is `len` bytes for this value's life
        unsafe { std::slice::from_raw_parts(self.p, self.len) }
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, borrowed mutably through `self`
        unsafe { std::slice::from_raw_parts_mut(self.p, self.len) }
    }
    pub fn page(&self, k: usize) -> &[u8] {
        &self.bytes()[k * PAGE..(k + 1) * PAGE]
    }

    /// Map `b` privately over this memory: every page reads the base until it is written. No
    /// vCPU may use the memory meanwhile (the VMM drops its vCPU first).
    pub fn map_base(&mut self, b: &RamBase) -> std::io::Result<()> {
        assert_eq!(b.len, self.len, "a RAM base of another size");
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::io::AsRawFd;
            mmap(
                self.len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_FIXED | libc::MAP_NORESERVE,
                b.fd.as_raw_fd(),
                self.p,
            )?;
        }
        #[cfg(not(target_os = "linux"))]
        {
            let src = b.view.bytes();
            self.bytes_mut().copy_from_slice(src);
        }
        Ok(())
    }

    /// Give the pages `pages` (ascending) back to `b`, the base this memory was mapped from last
    /// (Milestone 576, tentative number): afterwards each reads the base's bytes again, as after
    /// [`Mem::map_base`], and every other page stays mapped as it was. On Linux the written pages
    /// are dropped (`madvise(MADV_DONTNEED)` of a private mapping of the base), so the page map
    /// no longer names them; elsewhere the base's bytes are copied over them.
    pub fn drop_pages(&mut self, b: &RamBase, pages: &[u32]) -> std::io::Result<()> {
        assert_eq!(b.len, self.len, "a RAM base of another size");
        let mut i = 0;
        while i < pages.len() {
            let first = pages[i] as usize;
            let mut n = 1;
            while i + n < pages.len() && pages[i + n] as usize == first + n {
                n += 1;
            }
            i += n;
            assert!((first + n) * PAGE <= self.len, "a page past the end of RAM");
            #[cfg(target_os = "linux")]
            {
                // SAFETY: a range of this value's own mapping, borrowed mutably here
                let r = unsafe {
                    libc::madvise(
                        self.p.add(first * PAGE).cast(),
                        n * PAGE,
                        libc::MADV_DONTNEED,
                    )
                };
                if r != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                let at = first * PAGE..(first + n) * PAGE;
                let src = &b.view.bytes()[at.clone()];
                self.bytes_mut()[at].copy_from_slice(src);
            }
        }
        Ok(())
    }

    /// The pages that may differ from `base` (the base this memory was mapped from last; None:
    /// an anonymous mapping, whose untouched pages are zero), in ascending order. A page not
    /// listed holds exactly the base's bytes (or zeros).
    pub fn private_pages(&self, base: Option<&RamBase>) -> Vec<u32> {
        #[cfg(target_os = "linux")]
        if let Some(v) = self.pagemap_private() {
            return v;
        }
        let n = self.len / PAGE;
        (0..n)
            .filter(|&k| match base {
                Some(b) => self.page(k) != b.page(k),
                None => self.page(k).iter().any(|&x| x != 0),
            })
            .map(|k| k as u32)
            .collect()
    }

    /// RAM's tree hash continued from `h` (`hydo_hvm::ramtree`, Milestone 294), with `base` the
    /// base this memory was mapped from last: RAM's own pages ([`Mem::private_pages`]) hashed from
    /// their bytes on several threads, its other pages by the base's page hashes (made once per
    /// base, [`RamBase::leaves`]), and zero pages by a zero page's hash, without reading them. The
    /// value is the tree hash of the memory's bytes, whatever the base.
    pub fn tree_hash(&self, h: u64, base: Option<&RamBase>) -> u64 {
        self.tree_hash_own(h, base, &self.private_pages(base))
    }

    /// [`Mem::tree_hash`] with RAM's own pages given (`private`: [`Mem::private_pages`]'s answer).
    pub fn tree_hash_own(&self, h: u64, base: Option<&RamBase>, private: &[u32]) -> u64 {
        use hydo_hvm::ramtree;
        let n = self.len / PAGE;
        let mut own = vec![0u64; n.div_ceil(64)];
        for &k in private {
            own[k as usize / 64] |= 1 << (k % 64);
        }
        let known = base.map(|b| (b, b.leaves()));
        let zero = ramtree::zero_leaf();
        let ram = self.bytes();
        ramtree::tree_hash(h, ram.len(), ramtree::threads(), |k| {
            if own[k / 64] & (1 << (k % 64)) != 0 {
                ramtree::leaf(&ram[k * PAGE..(k + 1) * PAGE])
            } else {
                match known {
                    Some((b, l)) if b.nonzero(k) => l[k],
                    _ => zero,
                }
            }
        })
    }

    /// RAM's tree hash in the portable fingerprint's view ([`crate::portable::view`]) continued
    /// from `h`, with `base` the base this memory was mapped from last: a page whose neighbours
    /// and itself are the base's by the base's portable leaves ([`RamBase::portable_leaves`],
    /// made once per base; Milestone 474, tentative number), a zero page by a zero page's hash,
    /// and the others from their bytes on several threads. The view of a page reads the edges
    /// of the pages next to it, so a page next to one of RAM's own is read again. The value is
    /// the portable tree hash of the memory's bytes, whatever the base. `rules`: the view's rules
    /// ([`crate::portable::Rules`]).
    pub fn portable_tree_hash(&self, h: u64, base: Option<&RamBase>, rules: Rules) -> u64 {
        use hydo_hvm::ramtree;
        let n = self.len / PAGE;
        let mut own = vec![0u64; n.div_ceil(64)];
        for k in self.private_pages(base) {
            own[k as usize / 64] |= 1 << (k % 64);
        }
        let is_own = |k: usize| k < n && own[k / 64] & (1 << (k % 64)) != 0;
        let ram = self.bytes();
        let page = |k: usize| -> Option<&[u8]> {
            if k >= n {
                None
            } else if is_own(k) {
                Some(&ram[k * PAGE..(k + 1) * PAGE])
            } else {
                base.filter(|b| b.nonzero(k)).map(|b| b.page(k))
            }
        };
        let known = base.map(|b| (b, b.portable_leaves(rules)));
        let zero = ramtree::zero_leaf();
        ramtree::tree_hash(h, ram.len(), ramtree::threads(), |k| {
            if let Some((b, l)) = known {
                if !is_own(k) && (k == 0 || !is_own(k - 1)) && !is_own(k + 1) {
                    return if b.nonzero(k) { l[k] } else { zero };
                }
            }
            match page(k) {
                Some(p) => portable_leaf(k.checked_sub(1).and_then(page), p, page(k + 1), rules),
                None => zero,
            }
        })
    }

    /// The page map's answer: present and not the file's page, or swapped out.
    #[cfg(target_os = "linux")]
    fn pagemap_private(&self) -> Option<Vec<u32>> {
        use std::io::{Read, Seek, SeekFrom};
        const PRESENT: u64 = 1 << 63;
        const SWAP: u64 = 1 << 62;
        const FILE: u64 = 1 << 61;
        let mut f = std::fs::File::open("/proc/self/pagemap").ok()?;
        let n = self.len / PAGE;
        f.seek(SeekFrom::Start((self.p as u64 / PAGE as u64) * 8))
            .ok()?;
        let mut out = Vec::new();
        let mut buf = vec![0u8; 8 * 8192];
        let mut k = 0usize;
        while k < n {
            let m = (n - k).min(8192);
            f.read_exact(&mut buf[..8 * m]).ok()?;
            for i in 0..m {
                let e = u64::from_le_bytes(buf[8 * i..8 * i + 8].try_into().unwrap());
                if (e & PRESENT != 0 && e & FILE == 0) || e & SWAP != 0 {
                    out.push((k + i) as u32);
                }
            }
            k += m;
        }
        Some(out)
    }
}

impl Drop for Mem {
    fn drop(&mut self) {
        // SAFETY: the mapping made in the constructor; no vCPU uses it any more (the VMM drops
        // its vCPU first)
        unsafe {
            libc::munmap(self.p.cast(), self.len);
        }
    }
}

/// A page's leaf in the portable fingerprint's tree: the tree's hash of the page as
/// [`crate::portable::view`] reads it, given the page before (`prev`) and after it (`next`; None
/// for a zero page or none), with the view's `rules`.
pub fn portable_leaf(prev: Option<&[u8]>, page: &[u8], next: Option<&[u8]>, rules: Rules) -> u64 {
    let mut out = [0u8; PAGE];
    if crate::portable::view(prev, page, next, rules, &mut out) {
        hydo_hvm::ramtree::leaf(&out)
    } else {
        hydo_hvm::ramtree::leaf(page)
    }
}

/// A full RAM image that guest RAM and snapshots share (see the module documentation). Its
/// zero pages are holes of the file and are hashed without being read ([`RamBase::nonzero`]).
pub struct RamBase {
    #[cfg(target_os = "linux")]
    fd: std::os::fd::OwnedFd,
    /// the image, read-only (Linux: a shared mapping of the file; elsewhere a copy)
    view: Mem,
    len: usize,
    /// a bit per page: the page holds a nonzero byte
    nonzero: Vec<u64>,
    /// every page's tree hash (`hydo_hvm::ramtree::leaf`), made at the first fingerprint
    leaves: std::sync::OnceLock<Vec<u64>>,
    /// every page's leaf in the portable fingerprint's tree with its neighbours from the base,
    /// for each of the view's rules ([`Rules::index`]: a v3 guest's XSAVE rule, the epoch 10's
    /// stale images; [`RamBase::portable_leaves`]), each made at the first portable fingerprint
    /// with those rules
    portable: [std::sync::OnceLock<Vec<u64>>; Rules::COUNT],
}

// SAFETY: the view is never written after the base is made
unsafe impl Sync for RamBase {}

impl RamBase {
    /// A base made from `len` bytes of memory: `fill(k, put)` calls `put(bytes)` with page k's
    /// bytes, or not at all for a zero page.
    pub fn build(
        len: usize,
        fill: impl Fn(usize, &mut dyn FnMut(&[u8])),
    ) -> std::io::Result<RamBase> {
        assert!(len.is_multiple_of(PAGE));
        let n = len / PAGE;
        let mut nonzero = vec![0u64; n.div_ceil(64)];
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
            use std::os::unix::fs::FileExt;
            // SAFETY: a name and flags; the returned descriptor is owned below
            let fd = unsafe {
                libc::memfd_create(
                    c"hydo-kvm-ram".as_ptr(),
                    libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
                )
            };
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: the descriptor just returned, owned from here on
            let fd = unsafe { OwnedFd::from_raw_fd(fd) };
            let file = std::fs::File::from(fd);
            file.set_len(len as u64)?;
            let mut err = Ok(());
            for k in 0..n {
                fill(k, &mut |b: &[u8]| {
                    if b.iter().any(|&x| x != 0) {
                        nonzero[k / 64] |= 1 << (k % 64);
                        if err.is_ok() {
                            err = file.write_all_at(b, (k * PAGE) as u64);
                        }
                    }
                });
            }
            err?;
            // never written again: the snapshots' pages rely on it (F_SEAL_FUTURE_WRITE, not
            // F_SEAL_WRITE: before Linux 6.7 the latter refuses even a read-only shared mapping)
            // SAFETY: fcntl on the descriptor we own
            unsafe {
                libc::fcntl(
                    file.as_raw_fd(),
                    libc::F_ADD_SEALS,
                    libc::F_SEAL_SHRINK
                        | libc::F_SEAL_GROW
                        | libc::F_SEAL_FUTURE_WRITE
                        | libc::F_SEAL_SEAL,
                );
            }
            let p = mmap(
                len,
                libc::PROT_READ,
                libc::MAP_SHARED | libc::MAP_NORESERVE,
                file.as_raw_fd(),
                std::ptr::null_mut(),
            )?;
            Ok(RamBase {
                fd: file.into(),
                view: Mem { p, len },
                len,
                nonzero,
                leaves: Default::default(),
                portable: Default::default(),
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let mut view = Mem::anon(len)?;
            for k in 0..n {
                let dst = &mut view.bytes_mut()[k * PAGE..(k + 1) * PAGE];
                fill(k, &mut |b: &[u8]| {
                    if b.iter().any(|&x| x != 0) {
                        nonzero[k / 64] |= 1 << (k % 64);
                        dst.copy_from_slice(b);
                    }
                });
            }
            Ok(RamBase {
                view,
                len,
                nonzero,
                leaves: Default::default(),
                portable: Default::default(),
            })
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// Whether page k holds a nonzero byte (a zero page is a hole of the file: reading it
    /// through a mapping would give it memory, so the hash and the snapshots do not).
    pub fn nonzero(&self, k: usize) -> bool {
        self.nonzero[k / 64] & (1 << (k % 64)) != 0
    }
    /// Page k's bytes (read through the read-only view).
    pub fn page(&self, k: usize) -> &[u8] {
        self.view.page(k)
    }
    /// Every page's hash in RAM's tree hash (`hydo_hvm::ramtree`, Milestone 294), made at the
    /// first call on several threads: a zero page's without reading it.
    pub fn leaves(&self) -> &[u64] {
        use hydo_hvm::ramtree;
        self.leaves.get_or_init(|| {
            let zero = ramtree::zero_leaf();
            ramtree::leaves(self.len, ramtree::threads(), |k| {
                if self.nonzero(k) {
                    ramtree::leaf(self.page(k))
                } else {
                    zero
                }
            })
        })
    }
    /// Every page's leaf in the portable fingerprint's tree as the base alone gives it
    /// ([`portable_leaf`] of the page with the base's pages before and after it; Milestone 474,
    /// tentative number), made at the first call on several threads: a zero page's without
    /// reading it. `rules`: the view's rules ([`Rules`]).
    pub fn portable_leaves(&self, rules: Rules) -> &[u64] {
        use hydo_hvm::ramtree;
        self.portable[rules.index()].get_or_init(|| {
            let zero = ramtree::zero_leaf();
            let n = self.len / PAGE;
            let page = |k: usize| (k < n && self.nonzero(k)).then(|| self.page(k));
            ramtree::leaves(self.len, ramtree::threads(), |k| match page(k) {
                Some(p) => portable_leaf(k.checked_sub(1).and_then(page), p, page(k + 1), rules),
                None => zero,
            })
        })
    }
    /// The number of nonzero pages (what the base costs in memory).
    pub fn pages(&self) -> usize {
        self.nonzero.iter().map(|w| w.count_ones() as usize).sum()
    }
}

/// A RAM image: a base and the pages that differ from it.
#[derive(Clone, Default)]
pub struct RamImage {
    pub base: Option<Arc<RamBase>>,
    /// ascending page numbers, and their bytes (PAGE each, in that order)
    pub pages: Vec<u32>,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for RamImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "RamImage(base {} pages, {} pages of its own)",
            self.base.as_ref().map(|b| b.pages()).unwrap_or(0),
            self.pages.len()
        )
    }
}

impl RamImage {
    /// The bytes of page k of the image (None: a zero page).
    pub fn page(&self, k: usize) -> Option<&[u8]> {
        if let Ok(i) = self.pages.binary_search(&(k as u32)) {
            return Some(&self.data[i * PAGE..(i + 1) * PAGE]);
        }
        let b = self.base.as_ref()?;
        b.nonzero(k).then(|| b.page(k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 576 (tentative number): giving the written pages back gives the bytes of a new
    /// mapping of the base, and the page map then names none of them.
    #[test]
    fn written_pages_given_back_read_the_base() {
        let n = 64;
        let mut src = vec![0u8; n * PAGE];
        for k in [1usize, 2, 9, 40] {
            src[k * PAGE + 3] = k as u8;
        }
        let b = RamBase::build(n * PAGE, |k, put| put(&src[k * PAGE..(k + 1) * PAGE])).unwrap();
        let mut m = Mem::anon(n * PAGE).unwrap();
        m.map_base(&b).unwrap();
        for k in [0usize, 2, 3, 4, 40, 63] {
            m.bytes_mut()[k * PAGE + 7] = 0xaa;
        }
        let own = m.private_pages(Some(&b));
        assert_eq!(own, [0, 2, 3, 4, 40, 63]);
        m.drop_pages(&b, &own).unwrap();
        assert_eq!(m.bytes(), &src[..]);
        assert!(m.private_pages(Some(&b)).is_empty());
    }

    #[test]
    fn a_base_is_shared_and_only_written_pages_are_ram_s_own() {
        let n = 64 * PAGE;
        let mut boot = Mem::anon(n).unwrap();
        for k in [1usize, 2, 9, 40] {
            boot.bytes_mut()[k * PAGE..(k + 1) * PAGE].fill(k as u8);
        }
        // an anonymous mapping: its touched pages are its own (the page map, or a nonzero test)
        let own = boot.private_pages(None);
        for k in [1u32, 2, 9, 40] {
            assert!(own.contains(&k), "{own:?}");
        }
        let base = RamBase::build(n, |k, put| {
            if own.binary_search(&(k as u32)).is_ok() {
                put(boot.page(k));
            }
        })
        .unwrap();
        assert_eq!(base.pages(), 4);
        assert!(base.nonzero(9) && !base.nonzero(10));
        let mut ram = Mem::anon(n).unwrap();
        ram.map_base(&base).unwrap();
        assert_eq!(ram.bytes(), boot.bytes());
        assert!(ram.private_pages(Some(&base)).is_empty());
        // a write makes a page RAM's own; the base is unchanged
        ram.bytes_mut()[5 * PAGE + 3] = 7;
        ram.bytes_mut()[9 * PAGE] = 0;
        assert_eq!(ram.private_pages(Some(&base)), vec![5, 9]);
        assert_eq!(base.page(9)[0], 9);
        assert_eq!(base.page(5)[3], 0);
        // an image of RAM: the base and its own two pages
        let own = ram.private_pages(Some(&base));
        let mut data = Vec::new();
        for &k in &own {
            data.extend_from_slice(ram.page(k as usize));
        }
        let base = Arc::new(base);
        let img = RamImage {
            base: Some(base.clone()),
            pages: own,
            data,
        };
        assert_eq!(img.page(5).unwrap()[3], 7);
        assert_eq!(img.page(9).unwrap()[0], 0);
        assert_eq!(img.page(40).unwrap()[0], 40);
        assert!(img.page(41).is_none());
        // mapped again: every page of RAM's own is dropped at once
        ram.map_base(&base).unwrap();
        assert_eq!(ram.bytes(), boot.bytes());
        assert!(ram.private_pages(Some(&base)).is_empty());
    }

    /// Milestone 294: RAM's tree hash is the tree hash of its bytes, whether a page comes from
    /// RAM, from the base's page hashes, or is a zero page; one changed byte changes it.
    #[test]
    fn the_tree_hash_is_the_tree_hash_of_the_bytes() {
        use hydo_hvm::fnv::OFFSET;
        use hydo_hvm::ramtree::hash_bytes;
        // 3 MiB and a half chunk: two nodes of the tree, the second short
        let n = (3 << 20) + 256 * PAGE;
        let mut boot = Mem::anon(n).unwrap();
        for k in (0..n / PAGE).step_by(3) {
            boot.bytes_mut()[k * PAGE..(k + 1) * PAGE].fill((k % 251) as u8 + 1);
        }
        let flat = |m: &Mem| hash_bytes(OFFSET, m.bytes(), 1);
        assert_eq!(boot.tree_hash(OFFSET, None), flat(&boot));
        let base = RamBase::build(n, |k, put| put(boot.page(k))).unwrap();
        let mut ram = Mem::anon(n).unwrap();
        ram.map_base(&base).unwrap();
        let r0 = ram.tree_hash(OFFSET, Some(&base));
        assert_eq!(r0, flat(&boot));
        // pages written: RAM's own, hashed from their bytes
        ram.bytes_mut()[7 * PAGE + 5] = 0xa5;
        ram.bytes_mut()[(2 << 20) + 4 * PAGE] = 3;
        ram.bytes_mut()[n - 1] = 9;
        let r1 = ram.tree_hash(OFFSET, Some(&base));
        assert_eq!(r1, flat(&ram));
        assert_ne!(r1, r0);
        // a page written back to the base's bytes gives the base's value again
        let old = base.page(7)[5];
        ram.bytes_mut()[7 * PAGE + 5] = old;
        ram.bytes_mut()[(2 << 20) + 4 * PAGE] = base.page((2 << 20) / PAGE + 4)[0];
        ram.bytes_mut()[n - 1] = base.page(n / PAGE - 1)[PAGE - 1];
        assert_eq!(ram.tree_hash(OFFSET, Some(&base)), r0);
        // one changed byte anywhere: in a base page, in a zero page, in a page of RAM's own
        for at in [0, PAGE + 17, 3 * PAGE + 4095, (3 << 20) + 8, n - 8] {
            ram.bytes_mut()[at] ^= 0x40;
            assert_ne!(ram.tree_hash(OFFSET, Some(&base)), r0, "byte {at}");
            ram.bytes_mut()[at] ^= 0x40;
        }
        assert_eq!(ram.tree_hash(OFFSET, Some(&base)), r0);
    }

    /// Milestone 474 (tentative number): the portable tree hash with a base's portable leaves is
    /// the portable tree hash of the memory's bytes, also where RAM's own page is next to a base
    /// page whose view reads that neighbour's edge (an FXSAVE image that begins 16 bytes before
    /// a page), for every rule of the view: both XSAVE rules, with and without the epoch 10's
    /// stale images.
    #[test]
    fn the_portable_tree_hash_with_the_base_is_that_of_the_bytes() {
        use crate::portable::{MASK_AMD, MASK_INTEL};
        use hydo_hvm::fnv::OFFSET;
        let n = (3 << 20) + 256 * PAGE;
        let mut boot = Mem::anon(n).unwrap();
        for k in (0..n / PAGE).step_by(3) {
            boot.bytes_mut()[k * PAGE..(k + 1) * PAGE].fill((k % 251) as u8 + 1);
        }
        // an FXSAVE image that begins 16 bytes before page 10: its mask is in page 10's first
        // 32 bytes, and its x87 pointers in page 9's last 16
        let at = 10 * PAGE - 16;
        boot.bytes_mut()[at..at + 32].fill(0);
        boot.bytes_mut()[at + 28..at + 32].copy_from_slice(&MASK_AMD.to_le_bytes());
        boot.bytes_mut()[at + 8..at + 12].fill(0x61);
        // a mask word in the middle of page 30
        boot.bytes_mut()[30 * PAGE + 64..30 * PAGE + 68].copy_from_slice(&MASK_AMD.to_le_bytes());
        let copy = |m: &Mem| {
            let mut c = Mem::anon(n).unwrap();
            c.bytes_mut().copy_from_slice(m.bytes());
            c
        };
        let base = RamBase::build(n, |k, put| put(boot.page(k))).unwrap();
        let mut ram = Mem::anon(n).unwrap();
        ram.map_base(&base).unwrap();
        let all = [false, true]
            .into_iter()
            .flat_map(|xsave| [false, true].map(|stale| Rules { xsave, stale }));
        for rules in all.clone() {
            let flat = |m: &Mem| m.portable_tree_hash(OFFSET, None, rules);
            let r0 = ram.portable_tree_hash(OFFSET, Some(&base), rules);
            assert_eq!(r0, flat(&copy(&boot)), "{rules:?}");
            // the AMD mask reads as Intel's: the same value
            let mut intel = copy(&boot);
            intel.bytes_mut()[at + 28..at + 32].copy_from_slice(&MASK_INTEL.to_le_bytes());
            assert_eq!(flat(&intel), r0);
        }
        // page 10 written (RAM's own): page 9, the base's, reads its edge again
        ram.bytes_mut()[at + 28..at + 32].copy_from_slice(&[0, 0, 0, 0]);
        ram.bytes_mut()[20 * PAGE + 7] = 0x5a;
        ram.bytes_mut()[n - 1] = 9;
        for rules in all.clone() {
            let r1 = ram.portable_tree_hash(OFFSET, Some(&base), rules);
            assert_eq!(
                r1,
                copy(&ram).portable_tree_hash(OFFSET, None, rules),
                "{rules:?}"
            );
            assert_ne!(r1, boot.portable_tree_hash(OFFSET, None, rules));
        }
        // the image is stale now (its mask is gone, its x87 control word is 0x037f): with the
        // epoch 10's rule its pointers in page 9 read as AMD's zeros, without it they count
        ram.bytes_mut()[at..at + 2].copy_from_slice(&0x037fu16.to_le_bytes());
        let mut amd = copy(&ram);
        amd.bytes_mut()[at + 8..at + 16].fill(0);
        for rules in all {
            let r2 = ram.portable_tree_hash(OFFSET, Some(&base), rules);
            assert_eq!(
                r2,
                copy(&ram).portable_tree_hash(OFFSET, None, rules),
                "{rules:?}"
            );
            assert_eq!(
                r2 == amd.portable_tree_hash(OFFSET, None, rules),
                rules.stale,
                "{rules:?}"
            );
        }
    }
}
