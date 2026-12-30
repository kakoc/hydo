//! The pages a run wrote (Milestone 576, tentative number; docs/design/mac-cow.md, "The pages a
//! run wrote"): host work only, so the guest sees the same bytes and every value stays the same.
//!
//! A restore of a snapshot's own copy of guest RAM (`HVM_RAM_SHARE` off, the default on macOS 27
//! and later) compared every page of RAM with the snapshot, and a fingerprint hashed every page.
//! Both read all of guest RAM, although a run writes a small part of it. From a sync point, a
//! moment when RAM holds exactly a snapshot's bytes (right after the snapshot is taken or
//! restored), the engine keeps the list of the 16 KiB pages that something changed since:
//!
//! - **The guest's writes.** At a sync point all of guest RAM is made read-only at stage 2
//!   (`hv_vm_protect`, read and execute). The guest's first write to a page then stops the vCPU
//!   with a data abort at an address of RAM, which no device has (Hypervisor.framework reports
//!   it as a translation fault, `ESR 0x92000047`, not as a permission fault). The engine adds the page to the list, makes it writable again, and
//!   runs the vCPU on at once: the write is done again and nothing else happens. Such a stop is
//!   no exit of the guest: it is not counted, no interrupt is decided, and the guest's state is
//!   the same as without it.
//! - **The engine's writes.** The devices write guest RAM through one function, which names each
//!   page written (`crate::virtio::Ram::dirty`). The clock page's writes name their page too.
//!
//! A restore of the snapshot RAM is synced to then rewrites only the listed pages, each as the
//! full restore does it. Every other page holds the snapshot's bytes already. A fingerprint takes
//! the hash of every page that is not listed from a cache of the snapshot's page hashes
//! ([`crate::ramtree::hash_cached`]). Where the list cannot see every change (the function
//! contracts write breakpoints into RAM, the rewind mode of the spin observer copies pages back,
//! and RAM bases are mapped again at a restore), the engine does the full work, as before.
//! `HYDO_HVM_WRITTEN_PAGES=0` turns the list off. `HYDO_HVM_WRITTEN_CHECK=1` also does the full
//! work after each restore and fingerprint, and stops the engine if the two differ.

use crate::hv;
use crate::layout::{PG, RAM_BASE};
use crate::ramtree::{self, Cache};
use crate::vmm::Vmm;
use std::sync::atomic::{AtomicU64, Ordering};

/// A new snapshot identity: each take of a snapshot gets one, because the bytes it holds change.
pub fn next_id() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    N.fetch_add(1, Ordering::Relaxed) + 1
}

/// The pages (16 KiB) that one first write makes writable and puts on the list together: an
/// aligned group around the page written. Writes come in runs of pages, so fewer stops cost more
/// than the few pages a restore and a fingerprint then look at in vain.
pub const GROUP: usize = 4;

/// The snapshots whose page hashes are kept (S1, S0, and a run's own).
const CACHES: usize = 3;

/// The list of the pages changed since the last sync point (the module documentation).
pub struct Written {
    /// one bit per 16 KiB page of guest RAM
    bits: Vec<u64>,
    /// the pages whose bit is set, in the order they were first changed
    list: Vec<u32>,
    /// the snapshot whose bytes RAM held at the last sync point; 0: none
    pub sync: u64,
    /// RAM was changed by something the list does not see since the sync point
    pub lost: bool,
    /// guest RAM is read-only at stage 2 except the pages on the list
    pub armed: bool,
    /// `HYDO_HVM_WRITTEN_CHECK`: the full work after each restore and fingerprint, compared
    pub check: bool,
    /// the devices' writes, 4 KiB page indexes ([`crate::virtio::Ram::dirty`])
    pub dev: Vec<u64>,
    /// the page hashes of the snapshots last synced to, by snapshot
    caches: Vec<(u64, Cache)>,
    /// pairs of roots and the pages where their bytes may differ (sorted): the list at a root's
    /// take, when the list knew the root before (S0 and S1, so that a power cut's restore of S0
    /// in a run from S1 rewrites only those pages too)
    rels: Vec<((u64, u64), Vec<u32>)>,
}

impl Written {
    pub fn new(ram_size: u64, check: bool) -> Written {
        let pages = ram_size.div_ceil(PG) as usize;
        Written {
            bits: vec![0; pages.div_ceil(64)],
            list: Vec::new(),
            sync: 0,
            lost: false,
            armed: false,
            check,
            dev: Vec::new(),
            caches: Vec::new(),
            rels: Vec::new(),
        }
    }

    /// Page `pg` (16 KiB, from the start of RAM) changed.
    pub fn mark(&mut self, pg: usize) {
        let (w, b) = (pg / 64, 1u64 << (pg % 64));
        if let Some(x) = self.bits.get_mut(w) {
            if *x & b == 0 {
                *x |= b;
                self.list.push(pg as u32);
            }
        }
    }

    /// The bytes `off..off + len` of RAM changed.
    pub fn mark_bytes(&mut self, off: usize, len: usize) {
        if len == 0 {
            return;
        }
        let pg = PG as usize;
        for p in off / pg..=(off + len - 1) / pg {
            self.mark(p);
        }
    }

    /// The devices' writes onto the list.
    pub fn drain_dev(&mut self) {
        let dev = std::mem::take(&mut self.dev);
        let per = (PG as usize) / ramtree::PAGE;
        for &k in &dev {
            self.mark(k as usize / per);
        }
        self.dev = dev;
        self.dev.clear();
    }

    pub fn is_marked(&self, pg: usize) -> bool {
        self.bits
            .get(pg / 64)
            .is_some_and(|x| x & (1u64 << (pg % 64)) != 0)
    }

    /// The pages on the list, in the order they were first changed.
    pub fn pages(&self) -> &[u32] {
        &self.list
    }

    /// An empty list.
    pub fn clear(&mut self) {
        for &p in &self.list {
            self.bits[p as usize / 64] = 0;
        }
        self.list.clear();
    }

    /// The page hashes of snapshot `id` (made empty when new; the oldest other one goes).
    fn cache(&mut self, id: u64, len: usize) -> &mut Cache {
        if let Some(i) = self.caches.iter().position(|(c, _)| *c == id) {
            let e = self.caches.remove(i);
            self.caches.push(e);
        } else {
            if self.caches.len() >= CACHES {
                self.caches.remove(0);
            }
            self.caches.push((id, Cache::new(len)));
        }
        &mut self.caches.last_mut().expect("a cache").1
    }

    /// The pages where the roots `a` and `b` may differ, when known.
    fn rel(&self, a: u64, b: u64) -> Option<&[u32]> {
        self.rels
            .iter()
            .find(|((x, y), _)| (*x, *y) == (a, b) || (*x, *y) == (b, a))
            .map(|(_, v)| v.as_slice())
    }

    /// The roots `a` and `b` differ at most on `pages` (the oldest pair goes after 8).
    fn add_rel(&mut self, a: u64, b: u64, pages: Vec<u32>) {
        if self.rels.len() >= 8 {
            self.rels.remove(0);
        }
        self.rels.push(((a, b), pages));
    }

    /// Whether RAM holds snapshot `id`'s bytes except on the listed pages.
    pub fn knows(&self, id: u64) -> bool {
        id != 0 && self.sync == id && self.armed && !self.lost
    }
}

/// The runs of consecutive pages in `pages` (sorted), as (first, count).
fn runs(pages: &[u32]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for &p in pages {
        match out.last_mut() {
            Some((a, n)) if *a + *n == p => *n += 1,
            _ => out.push((p, 1)),
        }
    }
    out
}

impl Vmm {
    /// A stop of the vCPU at the guest's first write to a page since the sync point
    /// (the module documentation): the page goes on the list and becomes writable, and the caller
    /// runs the vCPU on at once. False for every other stop.
    pub(crate) fn wp_fault(&mut self, e: &hv::Exit) -> bool {
        let ec = (e.syndrome >> 26) & 0x3f;
        if ec != 0x24
            || self.sp.protected
            || self.sp.rw_on
            || e.pa < RAM_BASE
            || e.pa >= RAM_BASE + self.ram_size
        {
            return false;
        }
        let Some(w) = self.wp.as_deref_mut() else {
            return false;
        };
        if !w.armed {
            return false;
        }
        let pages = (self.ram_size / PG) as usize;
        let first = ((e.pa - RAM_BASE) / PG) as usize / GROUP * GROUP;
        let n = GROUP.min(pages - first);
        for p in first..first + n {
            w.mark(p);
        }
        hv::vm_protect(RAM_BASE + first as u64 * PG, n as u64 * PG, hv::RWX);
        if let Some(ph) = self.ph.as_deref() {
            ph.count(crate::phases::Count::Faults, 1);
        }
        true
    }

    /// The engine wrote the bytes `off..off + len` of guest RAM.
    pub(crate) fn wp_host(&mut self, off: usize, len: usize) {
        if let Some(w) = self.wp.as_deref_mut() {
            w.mark_bytes(off, len);
        }
    }

    /// The devices' writes onto the list (after each of their turns).
    pub(crate) fn wp_drain(&mut self) {
        if let Some(w) = self.wp.as_deref_mut() {
            if !w.dev.is_empty() {
                w.drain_dev();
            }
        }
    }

    /// A run in a mode whose writes the list does not see (the rewind mode): until the next
    /// full restore, every restore and fingerprint does the full work.
    pub(crate) fn wp_run_start(&mut self) {
        if self.sp.rw_on {
            if let Some(w) = self.wp.as_deref_mut() {
                w.lost = true;
            }
        }
    }

    /// The listed pages, sorted.
    pub(crate) fn wp_pages(&self) -> Vec<u32> {
        let mut v = self
            .wp
            .as_deref()
            .map_or_else(Vec::new, |w| w.pages().to_vec());
        v.sort_unstable();
        v
    }

    /// A snapshot taken now with the identity `id`: its root and the pages where it may differ
    /// from the root's bytes (sorted). A host snapshot (`root`: S0 and S1, which the runs
    /// restore), and any snapshot while the list does not know RAM, is a root of its own: the
    /// list starts again from it. Another (a run's own, mid-run) keeps the list's root and a copy
    /// of the list, and the list goes on, so that a restore of the root still knows every page
    /// written since.
    pub(crate) fn wp_take(&mut self, id: u64, root: bool) -> (u64, Vec<u32>) {
        self.wp_drain();
        match self.wp.as_deref() {
            None => return (id, Vec::new()),
            Some(w) if !root && w.knows(w.sync) => {
                let mut v = w.pages().to_vec();
                v.sort_unstable();
                return (w.sync, v);
            }
            _ => {}
        }
        if let Some(w) = self.wp.as_deref_mut() {
            if w.knows(w.sync) {
                // the new root differs from the old one only on the listed pages
                let mut v = w.pages().to_vec();
                v.sort_unstable();
                let old = w.sync;
                w.add_rel(old, id, v);
            }
        }
        self.wp_sync(id, &[], false);
        (id, Vec::new())
    }

    /// The pages a restore of a snapshot with the root `root` and the pages `own` rewrites, when
    /// the list knows RAM: RAM differs from its root's bytes only on the listed pages, that root
    /// from `root` only on the pages of their pair (none when they are one), and the snapshot
    /// from `root` only on `own`. So RAM differs from the snapshot only on those (sorted).
    pub(crate) fn wp_restore_pages(&mut self, root: u64, own: &[u32]) -> Option<Vec<u32>> {
        self.wp_drain();
        let rel = self
            .wp
            .as_deref()
            .filter(|w| w.knows(w.sync))
            .and_then(|w| {
                if w.sync == root {
                    Some(Vec::new())
                } else {
                    w.rel(w.sync, root).map(<[u32]>::to_vec)
                }
            });
        let rel = rel?;
        let mut v = self.wp_pages();
        v.extend_from_slice(&rel);
        v.extend_from_slice(own);
        v.sort_unstable();
        v.dedup();
        Some(v)
    }

    /// A sync point: RAM holds the bytes of the root `root` except on the pages `own`. The list
    /// starts as `own`, and all of guest RAM is read-only at stage 2 again. `fresh`: the VM was
    /// made again, so its RAM is mapped writable everywhere.
    pub(crate) fn wp_sync(&mut self, root: u64, own: &[u32], fresh: bool) {
        let rw_on = self.sp.rw_on;
        let size = self.ram_size;
        let Some(w) = self.wp.as_deref_mut() else {
            return;
        };
        w.drain_dev();
        if let Some(ph) = self.ph.as_deref() {
            ph.count(crate::phases::Count::Marked, w.pages().len() as u64);
        }
        let mut pages = w.pages().to_vec();
        w.clear();
        for &p in own {
            w.mark(p as usize);
        }
        w.sync = root;
        w.lost = rw_on;
        if rw_on {
            // the rewind mode keeps its own protections
            w.armed = false;
            return;
        }
        if w.armed && !fresh {
            // only the listed pages became writable
            pages.sort_unstable();
            for (p, n) in runs(&pages) {
                hv::vm_protect(RAM_BASE + p as u64 * PG, n as u64 * PG, hv::RX);
            }
        } else {
            hv::vm_protect(RAM_BASE, size, hv::RX);
        }
        w.armed = true;
    }

    /// The spin observer left stage 2 read-only everywhere: the listed pages writable again, so
    /// that the guest's next writes to them do not stop the vCPU once more.
    pub(crate) fn wp_reopen(&mut self) {
        let Some(w) = self.wp.as_deref() else {
            return;
        };
        if !w.armed {
            return;
        }
        let mut pages = w.pages().to_vec();
        pages.sort_unstable();
        for (p, n) in runs(&pages) {
            hv::vm_protect(RAM_BASE + p as u64 * PG, n as u64 * PG, hv::RWX);
        }
    }

    /// The spin observer leaves stage 2: read-only where the list keeps it so, else writable.
    pub(crate) fn wp_unprotect_flags(&self) -> u64 {
        if self.wp.as_deref().is_some_and(|w| w.armed) {
            hv::RX
        } else {
            hv::RWX
        }
    }

    /// The tree hash of guest RAM continued from `h` ([`crate::ramtree::hash_bytes_zskip`]'s
    /// value), from the page hashes of the snapshot RAM was synced to when the list knows it.
    pub(crate) fn wp_ram_hash(&mut self, h: u64) -> u64 {
        self.wp_drain();
        let threads = crate::ramtree::threads();
        let ram_len = self.ram.bytes().len();
        let known = self.wp.as_deref().is_some_and(|w| w.knows(w.sync));
        if !known {
            if let Some(ph) = self.ph.as_deref() {
                ph.count(
                    crate::phases::Count::FpHashed,
                    ram_len.div_ceil(ramtree::PAGE) as u64,
                );
            }
            return crate::ramtree::hash_bytes_zskip(h, self.ram.bytes(), threads);
        }
        let w = self.wp.as_deref_mut().expect("the list");
        let per = (PG as usize) / ramtree::PAGE;
        let bits = std::mem::take(&mut w.bits);
        let listed = w.pages().len();
        let check = w.check;
        let id = w.sync;
        let c = w.cache(id, ram_len);
        let before = if self.ph.is_some() { c.known() } else { 0 };
        let changed = |k: usize| {
            let pg = k / per;
            bits.get(pg / 64)
                .is_some_and(|x| x & (1u64 << (pg % 64)) != 0)
        };
        let v = ramtree::hash_cached(h, self.ram.bytes(), threads, c, &changed);
        if let Some(ph) = self.ph.as_deref() {
            let new = c.known() - before;
            ph.count(crate::phases::Count::FpHashed, (listed * per + new) as u64);
        }
        let w = self.wp.as_deref_mut().expect("the list");
        w.bits = bits;
        if check {
            let full = crate::ramtree::hash_bytes_zskip(h, self.ram.bytes(), threads);
            if full != v {
                crate::fatal(
                    3,
                    &format!(
                        "hvm: HYDO_HVM_WRITTEN_CHECK: the fingerprint's RAM hash from the written pages {v:016x} != {full:016x} of every page"
                    ),
                );
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_names_each_page_once_and_empties() {
        let mut w = Written::new(64 * PG, false);
        w.mark(3);
        w.mark(3);
        w.mark(70); // past the end: not RAM
        w.mark_bytes(PG as usize - 1, 2); // pages 0 and 1
        w.dev.extend([4 * 4 + 3, 63 * 4]); // 4 KiB pages: 16 KiB pages 4 and 63
        w.drain_dev();
        assert_eq!(w.pages(), &[3, 0, 1, 4, 63]);
        assert!(w.is_marked(63) && !w.is_marked(2));
        w.clear();
        assert!(w.pages().is_empty() && !w.is_marked(3) && !w.is_marked(63));
        w.mark(5);
        assert_eq!(w.pages(), &[5]);
    }

    #[test]
    fn runs_join_neighbours() {
        assert_eq!(runs(&[1, 2, 3, 7, 9, 10]), [(1, 3), (7, 1), (9, 2)]);
        assert!(runs(&[]).is_empty());
    }

    #[test]
    fn a_cache_is_kept_per_snapshot() {
        let mut w = Written::new(8 * PG, false);
        let len = 8 * PG as usize;
        let _ = w.cache(1, len);
        let _ = w.cache(2, len);
        let _ = w.cache(3, len);
        let _ = w.cache(1, len);
        let _ = w.cache(4, len);
        let ids: Vec<u64> = w.caches.iter().map(|(i, _)| *i).collect();
        assert_eq!(ids, [3, 1, 4]);
    }
}
