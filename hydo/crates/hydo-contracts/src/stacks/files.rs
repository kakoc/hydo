//! The end of a file in guest memory, read from a stop's dump (`DUMP`) as the kernel keeps it
//! (Milestone 449). A run that the engine ended (its exit budget spent, a SPIN, a halted guest)
//! cannot ask the guest's agent for a service's log any more: the guest does not run again. The
//! logs are files on a file system in RAM (`/tmp`, a tmpfs), so their bytes are in the kernel's
//! page cache, in the dump.
//!
//! - The file is found by its path from the root of each file system in RAM (`tmpfs`, `ramfs`
//!   and the initramfs's `rootfs`, in the kernel's list `super_blocks`), through the dentries'
//!   lists of children. A path under a mount point is found from the mounted file system's root
//!   (`/tmp/hydo/a.log` as `hydo/a.log` on the tmpfs of `/tmp`).
//! - Its pages are the entries of its `address_space`'s XArray (`i_pages`): a pointer to the
//!   page's `struct page` (a folio's first page), or a node of 64 slots.
//! - A `struct page` names its page frame by its place in the kernel's array of them
//!   (`vmemmap`). The kernel keeps that array's base in each memory section's
//!   `section_mem_map` (`mem_section`), for x86_64 and arm64 alike.
//!
//! Nothing runs in the guest, so reading a stop moves no fingerprint.

use super::btf::Btf;
use super::mem::{Dump, Phys, Space, PAGE};
use super::{kernel, linux};
use std::path::Path;

/// The end of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tail {
    /// The path asked for.
    pub path: String,
    /// The file's size.
    pub size: u64,
    /// Its last bytes (at most the `keep` asked for). A page that is not in memory reads as
    /// nothing.
    pub data: Vec<u8>,
}

/// The layouts the reader needs, in bytes.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub sb_list: u64,
    pub sb_type: u64,
    pub sb_root: u64,
    pub fs_name: u64,
    /// `dentry.d_name.name`
    pub d_name: u64,
    pub d_inode: u64,
    /// The list of a dentry's children and each child's place in its parent's list: the
    /// `list_head`s `d_subdirs` and `d_child` (Linux 6.6), or the `hlist`s `d_children` and
    /// `d_sib` (6.8 and later; `hlist` is true).
    pub d_children: u64,
    pub d_sib: u64,
    pub hlist: bool,
    pub i_size: u64,
    pub i_mapping: u64,
    /// `address_space.i_pages.xa_head`
    pub xa_head: u64,
    pub node_shift: u64,
    pub node_slots: u64,
    /// `struct page`'s size and its `index` and `mapping`
    pub page_size: u64,
    pub page_index: u64,
    pub page_mapping: u64,
}

impl Layout {
    /// The layouts of the kernel whose BTF is `b`.
    pub fn of(b: &Btf, l: &linux::Layout) -> Result<Layout, String> {
        let need = |s: &str, m: &str| {
            b.off(s, m)
                .ok_or(format!("the kernel's BTF has no {s}.{m}"))
        };
        let (d_children, d_sib, hlist) =
            match (b.off("dentry", "d_subdirs"), b.off("dentry", "d_child")) {
                (Some(a), Some(c)) => (a, c, false),
                _ => (
                    need("dentry", "d_children")?,
                    need("dentry", "d_sib")?,
                    true,
                ),
            };
        Ok(Layout {
            sb_list: need("super_block", "s_list")?,
            sb_type: need("super_block", "s_type")?,
            sb_root: need("super_block", "s_root")?,
            fs_name: need("file_system_type", "name")?,
            d_name: l.d_name,
            d_inode: need("dentry", "d_inode")?,
            d_children,
            d_sib,
            hlist,
            i_size: need("inode", "i_size")?,
            i_mapping: need("inode", "i_mapping")?,
            xa_head: need("address_space", "i_pages")? + need("xarray", "xa_head")?,
            node_shift: need("xa_node", "shift")?,
            node_slots: need("xa_node", "slots")?,
            page_size: b
                .struct_size("page")
                .ok_or("the kernel's BTF has no struct page")?,
            page_index: need("page", "index")?,
            page_mapping: need("page", "mapping")?,
        })
    }
}

/// The base of the kernel's array of `struct page` (`vmemmap`): the address of the first memory
/// section's `section_mem_map` that has a map, without its flags (`SECTION_MAP_MASK`). With
/// `CONFIG_SPARSEMEM_VMEMMAP` each section's map is coded as `vmemmap` itself.
pub fn vmemmap(k: &dyn Space, mem_section: u64, section_size: u64, map_off: u64) -> Option<u64> {
    // SPARSEMEM_EXTREME: `mem_section` points to the roots, each a page of sections
    let roots = k.u64(mem_section).filter(|&r| r != 0)?;
    let per_root = PAGE / section_size.max(1);
    for r in 0..(1u64 << 14) {
        let Some(root) = k.u64(roots + r * 8) else {
            break;
        };
        if root == 0 {
            continue;
        }
        for j in 0..per_root {
            let v = k.u64(root + j * section_size + map_off)?;
            // SECTION_MARKED_PRESENT and SECTION_HAS_MEM_MAP
            if v & 3 == 3 {
                return Some(v & !0x1f);
            }
        }
    }
    None
}

/// The dentry of `path` on a file system whose root dentry is `root`, or None.
pub fn lookup(k: &dyn Space, l: &Layout, root: u64, path: &[&str]) -> Option<u64> {
    let mut d = root;
    for name in path {
        d = child(k, l, d, name)?;
    }
    Some(d)
}

/// The child of dentry `d` named `name` that has an inode.
fn child(k: &dyn Space, l: &Layout, d: u64, name: &str) -> Option<u64> {
    let head = d + l.d_children;
    let mut p = k.u64(head)?;
    for _ in 0..100_000 {
        if p == 0 || (!l.hlist && p == head) {
            return None;
        }
        let c = p - l.d_sib;
        if k.u64(c + l.d_inode).is_some_and(|i| i != 0)
            && k.u64(c + l.d_name)
                .and_then(|n| k.cstr(n, 256))
                .is_some_and(|n| n == *name)
        {
            return Some(c);
        }
        p = k.u64(p)?;
    }
    None
}

fn xa_is_node(e: u64) -> bool {
    e & 3 == 2 && e > 4096
}

/// The entry of the XArray whose head is `head` at `index`: a `struct page` pointer, or None
/// (no page, or a value entry).
pub fn xa_load(k: &dyn Space, l: &Layout, head: u64, index: u64) -> Option<u64> {
    let mut e = head;
    if !xa_is_node(e) {
        // a head that is no node holds the entry of index 0 only
        return (index == 0 && e != 0 && e & 3 == 0).then_some(e);
    }
    for _ in 0..16 {
        let node = e - 2;
        let shift = k.bytes(node + l.node_shift, 1)?[0] as u64;
        if shift >= 64 {
            return None;
        }
        let mut off = (index >> shift) & 63;
        let mut x = k.u64(node + l.node_slots + off * 8)?;
        // a sibling entry: the slot of a larger folio's first page
        if x & 3 == 2 && (x >> 2) < 63 {
            off = x >> 2;
            x = k.u64(node + l.node_slots + off * 8)?;
        }
        if xa_is_node(x) {
            e = x;
            continue;
        }
        return (x != 0 && x & 3 == 0).then_some(x);
    }
    None
}

/// The last `keep` bytes of the file of `inode`: its size and the bytes. A page of the range that
/// is not in memory, or whose `struct page` is not the file's, ends the reading before it (the
/// bytes read after the last such gap are kept).
pub fn tail_of(
    k: &dyn Space,
    phys: &dyn Phys,
    l: &Layout,
    vmemmap: u64,
    inode: u64,
    keep: u64,
) -> Option<(u64, Vec<u8>)> {
    let size = k.u64(inode + l.i_size)?;
    let mapping = k.u64(inode + l.i_mapping)?;
    let head = k.u64(mapping + l.xa_head)?;
    let from = size.saturating_sub(keep);
    let mut out = Vec::new();
    let mut at = from;
    while at < size {
        let idx = at / PAGE;
        let end = ((idx + 1) * PAGE).min(size);
        let page = xa_load(k, l, head, idx)
            .filter(|&p| k.u64(p + l.page_mapping) == Some(mapping))
            .filter(|&p| p >= vmemmap && (p - vmemmap).is_multiple_of(l.page_size));
        let Some(p) = page else {
            out.clear();
            at = end;
            continue;
        };
        let first = k.u64(p + l.page_index)?;
        let pfn = (p - vmemmap) / l.page_size + idx.saturating_sub(first);
        let mut buf = vec![0u8; (end - at) as usize];
        if !phys.read(pfn * PAGE + at % PAGE, &mut buf) {
            out.clear();
        } else {
            out.extend_from_slice(&buf);
        }
        at = end;
    }
    Some((size, out))
}

/// The file systems in RAM: (their type, their root dentry), in the kernel's list's order.
fn ram_roots(k: &dyn Space, l: &Layout, super_blocks: u64) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut p = k.u64(super_blocks);
    let mut n = 0;
    while let Some(x) = p {
        if x == super_blocks || x == 0 || n > 4096 {
            break;
        }
        n += 1;
        let sb = x - l.sb_list;
        let ty = k
            .u64(sb + l.sb_type)
            .and_then(|t| k.u64(t + l.fs_name))
            .and_then(|s| k.cstr(s, 32))
            .unwrap_or_default();
        if matches!(ty.as_str(), "tmpfs" | "ramfs" | "rootfs") {
            if let Some(r) = k.u64(sb + l.sb_root).filter(|&r| r != 0) {
                out.push((ty, r));
            }
        }
        p = k.u64(x);
    }
    out
}

/// The inode of `path` on a file system in RAM: the whole path from a root first, then the
/// path without its first parts, from the mount point of a file system under it (at least a
/// folder and the file).
fn find(k: &dyn Space, l: &Layout, roots: &[(String, u64)], path: &str) -> Option<u64> {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let last = parts.len().saturating_sub(2);
    for skip in 0..=last {
        for (_, r) in roots {
            if let Some(d) = lookup(k, l, *r, &parts[skip..]) {
                if let Some(i) = k.u64(d + l.d_inode).filter(|&i| i != 0) {
                    return Some(i);
                }
            }
        }
    }
    None
}

/// The last `keep` bytes of each file of `paths` in the stop of `dump`, with the guest kernel's
/// `System.map` and, for a kernel that keeps no BTF in its image, its layouts. A file that is
/// not there is left out (its service did not start); the notes say what could not be read.
pub fn read_tails(
    dump: &Path,
    kernel_map: &str,
    kernel_btf: Option<&[u8]>,
    paths: &[String],
    keep: u64,
) -> Result<(Vec<Tail>, Vec<String>), String> {
    let d = Dump::open(dump)?;
    let kn = kernel(&d, kernel_map, kernel_btf)?;
    let l = Layout::of(&kn.btf, &kn.l)?;
    let need = |n: &str| {
        kn.syms
            .get(n)
            .ok_or(format!("the kernel's System.map has no {n}"))
    };
    let k = &kn.k;
    let ms = need("mem_section")?;
    let (ms_size, ms_map) = (
        kn.btf
            .struct_size("mem_section")
            .ok_or("the kernel's BTF has no struct mem_section")?,
        kn.btf
            .off("mem_section", "section_mem_map")
            .ok_or("the kernel's BTF has no mem_section.section_mem_map")?,
    );
    let vm = vmemmap(k, ms, ms_size, ms_map).ok_or("no memory section with a map (mem_section)")?;
    let roots = ram_roots(k, &l, need("super_blocks")?);
    let mut out = Vec::new();
    let mut notes = Vec::new();
    for p in paths {
        // a file that is not there is a service that did not start: no note
        let Some(i) = find(k, &l, &roots, p) else {
            continue;
        };
        match tail_of(k, &d, &l, vm, i, keep) {
            Some((size, data)) => out.push(Tail {
                path: p.clone(),
                size,
                data,
            }),
            None => notes.push(format!("{p}: its pages could not be read")),
        }
    }
    Ok((out, notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stacks::mem::Phys;

    /// Guest memory where a virtual address is its physical one.
    struct Flat(Vec<u8>);

    impl Space for Flat {
        fn phys(&self) -> &dyn Phys {
            &self.0
        }
        fn gpa(&self, va: u64) -> Option<u64> {
            Some(va)
        }
    }

    impl Flat {
        fn put(&mut self, at: u64, v: u64) {
            self.0[at as usize..at as usize + 8].copy_from_slice(&v.to_le_bytes());
        }
        fn str(&mut self, at: u64, s: &str) {
            self.0[at as usize..at as usize + s.len()].copy_from_slice(s.as_bytes());
        }
    }

    fn layout() -> Layout {
        Layout {
            sb_list: 0,
            sb_type: 8,
            sb_root: 16,
            fs_name: 0,
            d_name: 0,
            d_inode: 8,
            d_children: 16,
            d_sib: 32,
            hlist: false,
            i_size: 0,
            i_mapping: 8,
            xa_head: 0,
            node_shift: 0,
            node_slots: 8,
            page_size: 64,
            page_index: 0,
            page_mapping: 8,
        }
    }

    /// A tmpfs with `hydo/app.log` of 6000 bytes in two pages (the second at an XArray node), and
    /// the kernel's map of `struct page`: the reader finds the file under the mount point and
    /// reads its end from the right page frames.
    #[test]
    fn a_log_on_a_tmpfs_is_read_from_the_page_cache() {
        let l = layout();
        let mut m = Flat(vec![0u8; 64 * PAGE as usize]);
        // super_blocks -> one tmpfs super block
        let (sbs, sb, fstype) = (0x100u64, 0x200u64, 0x300u64);
        m.put(sbs, sb + l.sb_list);
        m.put(sb + l.sb_list, sbs);
        m.put(sb + l.sb_type, fstype);
        m.put(fstype, 0x380);
        m.str(0x380, "tmpfs\0");
        // dentries: root -> hydo -> app.log, each list a single child
        let (root, dir, file) = (0x1000u64, 0x1100u64, 0x1200u64);
        m.put(sb + l.sb_root, root);
        for (d, name, at) in [
            (root, "/", 0x1800u64),
            (dir, "hydo", 0x1810),
            (file, "app.log", 0x1820),
        ] {
            m.put(d + l.d_name, at);
            m.str(at, &format!("{name}\0"));
            m.put(d + l.d_inode, 0x5000 + d);
        }
        let link = |m: &mut Flat, parent: u64, c: u64| {
            m.put(parent + l.d_children, c + l.d_sib);
            m.put(c + l.d_sib, parent + l.d_children);
        };
        link(&mut m, root, dir);
        link(&mut m, dir, file);
        // the inode, its mapping and an XArray node of shift 0 with pages 0 and 1
        let (inode, mapping, node) = (0x5000 + file, 0x3000u64, 0x3200u64);
        m.put(inode + l.i_size, 6000);
        m.put(inode + l.i_mapping, mapping);
        m.put(mapping + l.xa_head, node + 2);
        let vmemmap = 0x4000u64;
        // the file's pages are the page frames 20 and 9
        let (p0, p1) = (vmemmap + 20 * 64, vmemmap + 9 * 64);
        m.put(node + l.node_slots, p0);
        m.put(node + l.node_slots + 8, p1);
        for (p, i) in [(p0, 0), (p1, 1)] {
            m.put(p + l.page_index, i);
            m.put(p + l.page_mapping, mapping);
        }
        let text: Vec<u8> = (0..6000).map(|i| b'a' + (i % 26) as u8).collect();
        m.0[20 * PAGE as usize..21 * PAGE as usize].copy_from_slice(&text[..PAGE as usize]);
        m.0[9 * PAGE as usize..9 * PAGE as usize + 6000 - PAGE as usize]
            .copy_from_slice(&text[PAGE as usize..]);
        let roots = ram_roots(&m, &l, sbs);
        assert_eq!(roots, vec![("tmpfs".to_string(), root)]);
        let i = find(&m, &l, &roots, "/tmp/hydo/app.log").expect("found under /tmp");
        assert_eq!(i, inode);
        assert!(find(&m, &l, &roots, "/tmp/hydo/db.log").is_none());
        let (size, data) = tail_of(&m, &m.0, &l, vmemmap, i, 3000).unwrap();
        assert_eq!(size, 6000);
        assert_eq!(data, text[3000..]);
        // a page whose struct page names another file is not the file's
        m.put(p0 + l.page_mapping, 0x9999);
        let (_, data) = tail_of(&m, &m.0, &l, vmemmap, i, 6000).unwrap();
        assert_eq!(data, text[PAGE as usize..]);
    }

    /// The base of the array of `struct page` is each section's map without its flags.
    #[test]
    fn vmemmap_is_a_sections_map() {
        let mut m = Flat(vec![0u8; 4 * PAGE as usize]);
        let (ms, roots, root) = (0x10u64, 0x1000u64, 0x2000u64);
        m.put(ms, roots);
        m.put(roots + 8, root);
        // the second section of the root has a map: vmemmap 0xfffffffeffe00000 coded with flags
        m.put(root + 16, 0xffff_fffe_ffe0_0000 | 0b111);
        assert_eq!(vmemmap(&m, ms, 16, 0), Some(0xffff_fffe_ffe0_0000));
    }
}
