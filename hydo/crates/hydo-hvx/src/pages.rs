//! A saved copy of guest RAM or of the data partition, kept in memory as its non-zero 4 KiB
//! blocks only. A fresh VM's RAM and disk pages are zero (the module allocates them zeroed), so
//! restoring into one writes only these blocks: the same bytes as the C engine's full copy back,
//! with less memory and less copying.

pub const BLOCK: usize = 4096;

#[derive(Clone, Default)]
pub struct Pages {
    len: usize,
    idx: Vec<u32>,
    data: Vec<u8>,
}

impl Pages {
    /// Save `src` (any length; the last block may be short).
    pub fn store(src: &[u8]) -> Pages {
        Pages::store_present(src, None)
    }

    /// [`Pages::store`] that leaves out, without reading them, the blocks that `present` marks
    /// absent (M451: a sparse disk's pages that were never written, which read as zero). `None`:
    /// every block is read. The result is [`Pages::store`]'s.
    ///
    /// Milestone 467: a large `src` is read on several threads ([`crate::par`]): each finds the
    /// non-zero blocks of its part, then each copies its blocks into its own place of the saved
    /// bytes. The blocks and their order are one thread's.
    pub fn store_present(src: &[u8], present: Option<&[bool]>) -> Pages {
        let nblocks = src.len().div_ceil(BLOCK);
        let keep = |i: usize| {
            present.is_none_or(|p| p.get(i).copied().unwrap_or(true))
                && !crate::fnv::is_zero(&src[i * BLOCK..(i * BLOCK + BLOCK).min(src.len())])
        };
        let n = crate::par::threads(src.len());
        if n <= 1 {
            let mut p = Pages {
                len: src.len(),
                idx: Vec::new(),
                data: Vec::new(),
            };
            for i in 0..nblocks {
                if keep(i) {
                    p.idx.push(i as u32);
                    p.data
                        .extend_from_slice(&src[i * BLOCK..(i * BLOCK + BLOCK).min(src.len())]);
                }
            }
            return p;
        }
        let per = nblocks.div_ceil(n);
        let parts: Vec<Vec<u32>> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..n)
                .map(|k| {
                    s.spawn(move || {
                        (k * per..((k + 1) * per).min(nblocks))
                            .filter(|&i| keep(i))
                            .map(|i| i as u32)
                            .collect::<Vec<u32>>()
                    })
                })
                .collect();
            hs.into_iter()
                .map(|h| h.join().expect("a scan thread"))
                .collect()
        });
        let blen = |i: u32| BLOCK.min(src.len() - i as usize * BLOCK);
        let sizes: Vec<usize> = parts
            .iter()
            .map(|v| v.iter().map(|&i| blen(i)).sum())
            .collect();
        let mut data = vec![0u8; sizes.iter().sum()];
        std::thread::scope(|s| {
            let mut rest: &mut [u8] = &mut data;
            for (v, &sz) in parts.iter().zip(&sizes) {
                let (d, r) = std::mem::take(&mut rest).split_at_mut(sz);
                rest = r;
                s.spawn(move || {
                    let mut off = 0;
                    for &i in v {
                        let (a, l) = (i as usize * BLOCK, blen(i));
                        d[off..off + l].copy_from_slice(&src[a..a + l]);
                        off += l;
                    }
                });
            }
        });
        Pages {
            len: src.len(),
            idx: parts.concat(),
            data,
        }
    }

    /// The saved length in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many blocks are not zero.
    pub fn nonzero_blocks(&self) -> usize {
        self.idx.len()
    }

    /// Write the saved bytes into `dst`, which must be all zero (a fresh VM's RAM or disk).
    /// Milestone 467: many saved bytes are written on several threads, each its own blocks.
    pub fn load_into_zero(&self, dst: &mut [u8]) {
        assert_eq!(dst.len(), self.len, "restore size");
        let n = crate::par::threads(self.data.len());
        // where each saved block's bytes start in `data`: every block but a short last one is
        // BLOCK bytes, so block k of idx starts at k * BLOCK
        let one = |idx: &[u32], first: usize, dst: &mut [u8], base: usize| {
            for (k, &i) in idx.iter().enumerate() {
                let at = i as usize * BLOCK;
                let len = BLOCK.min(self.len - at);
                let off = (first + k) * BLOCK;
                dst[at - base..at - base + len].copy_from_slice(&self.data[off..off + len]);
            }
        };
        if n <= 1 {
            one(&self.idx, 0, dst, 0);
            return;
        }
        // equal parts of dst at block bounds; each thread writes the saved blocks in its part
        let part = self.len.div_ceil(n).next_multiple_of(BLOCK).max(BLOCK);
        std::thread::scope(|s| {
            for (k, d) in dst.chunks_mut(part).enumerate() {
                let (lo, hi) = ((k * part / BLOCK) as u32, ((k + 1) * part / BLOCK) as u32);
                let a = self.idx.partition_point(|&i| i < lo);
                let b = self.idx.partition_point(|&i| i < hi);
                let idx = &self.idx[a..b];
                let one = &one;
                s.spawn(move || one(idx, a, d, k * part));
            }
        });
    }

    /// Write the saved bytes into `dst` whatever it holds (zero blocks are written as zeros).
    pub fn load_into(&self, dst: &mut [u8]) {
        assert_eq!(dst.len(), self.len, "restore size");
        let mut next = self.idx.iter().peekable();
        let mut off = 0;
        for (i, d) in dst.chunks_mut(BLOCK).enumerate() {
            if next.peek() == Some(&&(i as u32)) {
                next.next();
                d.copy_from_slice(&self.data[off..off + d.len()]);
                off += d.len();
            } else {
                d.fill(0);
            }
        }
    }

    /// HVX_EXPLORE_DIRTY: compare `cur` with the saved bytes 4 KiB block by block: (blocks,
    /// blocks that differ, saved blocks that are not zero, blocks of `cur` that are not zero).
    pub fn diff(&self, cur: &[u8]) -> (u64, u64, u64, u64) {
        let mut next = self.idx.iter().peekable();
        let mut off = 0;
        let (mut n, mut diff, mut nz, mut curnz) = (0u64, 0u64, 0u64, 0u64);
        for (i, c) in cur.chunks(BLOCK).enumerate() {
            n += 1;
            let saved: Option<&[u8]> = if next.peek() == Some(&&(i as u32)) {
                next.next();
                let l = c.len().min(self.len.saturating_sub(i * BLOCK));
                let s = &self.data[off..off + l];
                off += l;
                Some(s)
            } else {
                None
            };
            let cz = crate::fnv::is_zero(c);
            if !cz {
                curnz += 1;
            }
            match saved {
                Some(s) => {
                    nz += 1;
                    if s != c {
                        diff += 1;
                    }
                }
                None => {
                    if !cz {
                        diff += 1;
                    }
                }
            }
        }
        (n, diff, nz, curnz)
    }

    /// The indices of the saved (non-zero) blocks, ascending.
    pub fn idx(&self) -> &[u32] {
        &self.idx
    }

    /// The saved bytes of block `i`, None when it is zero.
    pub fn block(&self, i: u32) -> Option<&[u8]> {
        let k = self.idx.binary_search(&i).ok()?;
        let at = k * BLOCK;
        let n = BLOCK.min(self.len - i as usize * BLOCK);
        Some(&self.data[at..at + n])
    }

    /// M138, an in-place restore: write block `i` of `dst` as a fresh VM restored from these
    /// pages would hold it: the saved block, else `under`'s (what a fresh VM holds before the
    /// restore), else zeros.
    pub fn put_block(&self, under: Option<&Pages>, i: u32, dst: &mut [u8]) {
        let at = i as usize * BLOCK;
        if at >= dst.len() {
            return;
        }
        let d = &mut dst[at..(at + BLOCK).min(self.len)];
        match self.block(i).or_else(|| under.and_then(|u| u.block(i))) {
            Some(src) => d.copy_from_slice(src),
            None => d.fill(0),
        }
    }

    /// The whole saved bytes (a diagnostic: HVX_EXPLORE_DURABLE_OUT).
    pub fn to_vec(&self) -> Vec<u8> {
        let mut v = vec![0u8; self.len];
        self.load_into_zero(&mut v);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_present_skips_absent_blocks() {
        // M451: the blocks of a sparse disk that were never written read as zero
        let mut src = vec![0u8; 3 * BLOCK + 10];
        src[1] = 1;
        src[2 * BLOCK] = 2;
        let p = Pages::store_present(&src, Some(&[true, false, true, true]));
        assert_eq!(p.to_vec(), Pages::store(&src).to_vec());
        assert_eq!(p.idx(), &[0, 2]);
        let mut junk = src.clone();
        junk[BLOCK + 3] = 9;
        let q = Pages::store_present(&junk, Some(&[true, false, true, true]));
        assert_eq!(q.to_vec(), src);
    }

    #[test]
    fn large_pages_on_threads_are_one_threads() {
        // Milestone 467: above crate::par::PAR_MIN the work is on several threads
        let len = crate::par::PAR_MIN + 5 * BLOCK + 123;
        let mut src = vec![0u8; len];
        for i in (0..len).step_by(3 * BLOCK + 17) {
            src[i] = (i % 251) as u8 | 1;
        }
        src[len - 1] = 5;
        let p = Pages::store(&src);
        let mut idx = Vec::new();
        let mut data = Vec::new();
        for (i, b) in src.chunks(BLOCK).enumerate() {
            if b.iter().any(|&x| x != 0) {
                idx.push(i as u32);
                data.extend_from_slice(b);
            }
        }
        assert_eq!(p.idx(), &idx[..]);
        assert!(p.data == data);
        let present: Vec<bool> = (0..len.div_ceil(BLOCK)).map(|i| i % 5 != 0).collect();
        let q = Pages::store_present(&src, Some(&present));
        let want: Vec<u32> = idx.iter().copied().filter(|&i| i % 5 != 0).collect();
        assert_eq!(q.idx(), &want[..]);
        let mut z = vec![0u8; len];
        p.load_into_zero(&mut z);
        assert!(z == src);
    }

    #[test]
    fn round_trip() {
        let mut src = vec![0u8; 3 * BLOCK + 700];
        src[5] = 1;
        src[2 * BLOCK + 9] = 2;
        src[3 * BLOCK + 699] = 3;
        let p = Pages::store(&src);
        assert_eq!(p.nonzero_blocks(), 3);
        let mut z = vec![0u8; src.len()];
        p.load_into_zero(&mut z);
        assert_eq!(z, src);
        let mut d = vec![7u8; src.len()];
        p.load_into(&mut d);
        assert_eq!(d, src);
        assert_eq!(p.to_vec(), src);
        assert_eq!(p.idx(), &[0, 2, 3]);
        assert_eq!(p.block(1), None);
        assert_eq!(p.block(3).unwrap().len(), 700);
        // put_block: the saved block, else the one under, else zeros
        let mut under_src = vec![0u8; src.len()];
        under_src[BLOCK + 3] = 4;
        let under = Pages::store(&under_src);
        let mut d = vec![9u8; src.len()];
        for i in 0..4 {
            p.put_block(Some(&under), i, &mut d);
        }
        let mut want = src.clone();
        want[BLOCK + 3] = 4;
        assert_eq!(d, want);
        p.put_block(None, 1, &mut d);
        assert_eq!(d, src);
        let mut cur = src.clone();
        assert_eq!(p.diff(&cur), (4, 0, 3, 3));
        cur[5] = 0; // block 0 now zero
        cur[BLOCK + 1] = 9; // block 1 now non-zero
        assert_eq!(p.diff(&cur), (4, 2, 3, 3));
    }
}
