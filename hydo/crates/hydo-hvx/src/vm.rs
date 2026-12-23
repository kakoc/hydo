//! One VM on `/dev/hvx` (Linux): the device file, guest RAM and the disk window mapped into this
//! process, typed ioctls, and the console as `hvx_stack_verify.c`'s `struct boot` keeps it.

use crate::abi::*;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

/// hvx_stack_verify.c's `UBUF_CAP`: the reconstructed console is at most 1 MiB.
pub const UBUF_CAP: usize = 1 << 20;

pub struct Vm {
    fd: OwnedFd,
    mem: *mut u8,
    mem_size: usize,
    disk: *mut u8,
    disk_len: usize,
    /// M138: the VM has the host-call port (made with HVX_VM_HOSTCALL by a module that has it).
    pub hc: bool,
    /// M138: the VM keeps the dirty-page log (HVX_VM_DIRTY_LOG by a module that has it).
    pub dl: bool,
    /// M451: the disk is sparse (HVX_DISK_SPARSE): its pages take memory when first written or
    /// touched through the disk window.
    pub sparse: bool,
    /// Milestone 527 (tentative number): the sparse disk reads the image file as the guest
    /// touches it (HVX_SET_DISK_BASE), so it holds memory only for the pages touched.
    pub based: bool,
    /// Milestone 470 (tentative number): the VM has the CMOS clock (HVX_VM_CMOS_CLOCK by a
    /// module that has it).
    pub cmos: bool,
    /// Milestone 491 (tentative number): the VM records the guest's last exits
    /// (HVX_VM_EXIT_WINDOW by a module that has it; [`Vm::exit_window`]).
    pub ew: bool,
}

// SAFETY: the mappings belong to this value only; the module serialises ioctls per VM.
unsafe impl Send for Vm {}

fn ret(r: libc::c_int) -> io::Result<()> {
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl Vm {
    /// Open the device (a new VM per open file).
    pub fn open(dev: &str) -> io::Result<Vm> {
        let c = std::ffi::CString::new(dev).map_err(|_| io::Error::other("device path"))?;
        // SAFETY: a plain open(2)
        let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Vm {
            // SAFETY: fd is a fresh descriptor we own
            fd: unsafe { OwnedFd::from_raw_fd(fd) },
            mem: std::ptr::null_mut(),
            mem_size: 0,
            disk: std::ptr::null_mut(),
            disk_len: 0,
            hc: false,
            dl: false,
            based: false,
            sparse: false,
            cmos: false,
            ew: false,
        })
    }

    /// The device number of the opened device (Milestone 494: which module this VM is on).
    pub fn rdev(&self) -> Option<u64> {
        std::fs::File::from(self.fd.try_clone().ok()?)
            .metadata()
            .ok()
            .map(|m| std::os::unix::fs::MetadataExt::rdev(&m))
    }

    /// A raw ioctl with a pointer argument.
    ///
    /// # Safety
    /// `arg` must point to the struct the request number encodes (or a larger buffer the
    /// module's handler copies, as for HVX_GET_CONSOLE).
    pub unsafe fn ioctl_ptr<T>(&self, req: u64, arg: *mut T) -> io::Result<()> {
        loop {
            // SAFETY: by the caller
            let r = unsafe { libc::ioctl(self.fd.as_raw_fd(), req as _, arg) };
            if r < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return ret(r);
        }
    }

    /// ioctl with a typed in/out struct (EINTR retried).
    pub fn io<T: Pod>(&self, req: u64, arg: &mut T) -> io::Result<()> {
        // SAFETY: req is one of the ABI's numbers for T (the callers use the typed wrappers)
        unsafe { self.ioctl_ptr(req, arg as *mut T) }
    }

    /// ioctl that must not be retried on EINTR (the run calls: the caller decides).
    pub fn io_once<T: Pod>(&self, req: u64, arg: &mut T) -> io::Result<()> {
        // SAFETY: as io()
        ret(unsafe { libc::ioctl(self.fd.as_raw_fd(), req as _, arg as *mut T) })
    }

    pub fn create(&mut self, cfg: &hvx_config) -> io::Result<()> {
        let mut c = *cfg;
        self.io(HVX_CREATE_VM, &mut c)
    }

    /// mmap guest RAM (offset 0).
    pub fn map_ram(&mut self, size: usize) -> io::Result<()> {
        self.mem = self.map(size, 0)?;
        self.mem_size = size;
        Ok(())
    }

    /// mmap the disk window.
    pub fn map_disk(&mut self, len: usize) -> io::Result<()> {
        self.disk = self.map(len, HVX_DISK_MMAP_PGOFF * 4096)?;
        self.disk_len = len;
        Ok(())
    }

    /// Map every page of guest RAM and of `[off, off + len)` of the disk window into this process
    /// now (MADV_POPULATE_WRITE, Linux 5.14), so that a later restore and fingerprint take no
    /// page faults. Only the page tables change; the pages and their bytes are the module's.
    pub fn populate(&self, disk_off: usize, disk_len: usize) {
        const MADV_POPULATE_WRITE: libc::c_int = 23;
        // SAFETY: madvise on our own mappings; failure (an older kernel) is harmless
        unsafe {
            if !self.mem.is_null() {
                libc::madvise(self.mem as *mut _, self.mem_size, MADV_POPULATE_WRITE);
            }
            // M451: touching a sparse disk's pages would give every one of them memory
            if !self.disk.is_null() && !self.sparse && disk_off + disk_len <= self.disk_len {
                let page = disk_off & !4095;
                let len = disk_off + disk_len - page;
                libc::madvise(self.disk.add(page) as *mut _, len, MADV_POPULATE_WRITE);
            }
        }
    }

    fn map(&self, len: usize, off: u64) -> io::Result<*mut u8> {
        // SAFETY: a shared mapping of the device file
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                self.fd.as_raw_fd(),
                off as libc::off_t,
            )
        };
        if p == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(p as *mut u8)
    }

    pub fn mem(&self) -> &[u8] {
        if self.mem.is_null() {
            return &[];
        }
        // SAFETY: mapped with mem_size bytes for the life of self
        unsafe { std::slice::from_raw_parts(self.mem, self.mem_size) }
    }

    pub fn mem_mut(&mut self) -> &mut [u8] {
        if self.mem.is_null() {
            return &mut [];
        }
        // SAFETY: as mem(); &mut self gives exclusive access from this process
        unsafe { std::slice::from_raw_parts_mut(self.mem, self.mem_size) }
    }

    pub fn disk(&self) -> &[u8] {
        if self.disk.is_null() {
            return &[];
        }
        // SAFETY: mapped with disk_len bytes for the life of self
        unsafe { std::slice::from_raw_parts(self.disk, self.disk_len) }
    }

    pub fn disk_mut(&mut self) -> &mut [u8] {
        if self.disk.is_null() {
            return &mut [];
        }
        // SAFETY: as disk()
        unsafe { std::slice::from_raw_parts_mut(self.disk, self.disk_len) }
    }

    pub fn get_snapshot(&self, s: &mut hvx_snapshot) -> io::Result<()> {
        // SAFETY: HVX_GET_SNAPSHOT takes a struct hvx_snapshot
        unsafe { self.ioctl_ptr(HVX_GET_SNAPSHOT, s as *mut hvx_snapshot) }
    }

    pub fn set_snapshot(&self, s: &hvx_snapshot) -> io::Result<()> {
        // SAFETY: the module only reads the struct
        unsafe {
            self.ioctl_ptr(
                HVX_SET_SNAPSHOT,
                s as *const hvx_snapshot as *mut hvx_snapshot,
            )
        }
    }

    pub fn set_vcpu(&self, i: u32) -> io::Result<()> {
        let mut i = i;
        // SAFETY: HVX_SET_VCPU takes a __u32
        unsafe { self.ioctl_ptr(HVX_SET_VCPU, &mut i as *mut u32) }
    }

    /// HVX_GET_CONSOLE into `buf` (retried on EINTR only; the caller retries on ENOMEM).
    pub fn get_console(&self, buf: &mut hvx_console) -> io::Result<()> {
        // SAFETY: the handler writes at most sizeof(struct hvx_console) bytes
        unsafe { self.ioctl_ptr(HVX_GET_CONSOLE, buf as *mut hvx_console) }
    }

    pub fn reset_ftstat(&self) -> io::Result<()> {
        // SAFETY: an _IO request without an argument
        ret(unsafe { libc::ioctl(self.fd.as_raw_fd(), HVX_RESET_FTSTAT as _, 0) })
    }

    /// HVX_GET_CAPS (M203): the `HVX_VM_*` flags this module acts on. `Ok(None)` for a module
    /// older than Milestone 203, which refuses the request (ENOTTY) and ignores flags above
    /// `HVX_VM_DIRTY_LOG`.
    pub fn caps(&self) -> io::Result<Option<u32>> {
        Ok(self.caps_all()?.map(|c| c.vm_flags))
    }

    /// HVX_GET_CAPS with every field (M451: `disk_flags`, `disk_max_mib`). `Ok(None)` for a
    /// module older than Milestone 203.
    pub fn caps_all(&self) -> io::Result<Option<hvx_caps>> {
        let mut c = hvx_caps::default();
        match self.io(HVX_GET_CAPS, &mut c) {
            Ok(()) => Ok(Some(c)),
            Err(e) if e.raw_os_error() == Some(libc::ENOTTY) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// HVX_GET_DISK_MAP (M451): one bit per disk page, set when the page holds memory (a page
    /// of a sparse disk that was never written reads as zero), and the count of such pages.
    pub fn disk_map(&self) -> io::Result<(Vec<u64>, u64)> {
        let n = self.disk_len.div_ceil(4096) as u64;
        let mut bits = vec![0u64; n.div_ceil(64) as usize];
        let mut m = hvx_disk_map {
            bitmap: bits.as_mut_ptr() as u64,
            n_pages: n,
            present: 0,
        };
        self.io(HVX_GET_DISK_MAP, &mut m)?;
        Ok((bits, m.present))
    }

    /// HVX_SET_DISK_BASE (Milestone 527, tentative number): `file` under this VM's sparse disk;
    /// a page without memory whose bit in `bits` is set reads as the file's bytes. The module
    /// keeps its own reference to the file.
    pub fn set_disk_base(&self, file: &std::fs::File, bits: &[u64]) -> io::Result<()> {
        let n = self.disk_len.div_ceil(4096) as u64;
        if (bits.len() as u64) < n.div_ceil(64) {
            return Err(io::Error::other("the bitmap is shorter than the disk"));
        }
        let mut b = hvx_disk_base {
            fd: file.as_raw_fd(),
            reserved: 0,
            bitmap: bits.as_ptr() as u64,
            n_pages: n,
        };
        self.io(HVX_SET_DISK_BASE, &mut b)
    }

    /// HVX_RESET_VM (M138): the VM as HVX_CREATE_VM left it, RAM and disk contents aside.
    pub fn reset(&self) -> io::Result<()> {
        // SAFETY: an _IO request without an argument
        ret(unsafe { libc::ioctl(self.fd.as_raw_fd(), HVX_RESET_VM as _, 0) })
    }

    /// HVX_GET_DIRTY (M138): the RAM and disk dirty bitmaps (one bit per 4 KiB page), cleared
    /// after with `clear`. `ram`/`disk` must have room for every page (or be empty to skip).
    pub fn get_dirty(
        &self,
        ram: &mut [u64],
        disk: &mut [u64],
        clear: bool,
    ) -> io::Result<hvx_dirty> {
        let mut d = hvx_dirty {
            ram_addr: if ram.is_empty() {
                0
            } else {
                ram.as_mut_ptr() as u64
            },
            ram_bytes: (ram.len() * 8) as u64,
            disk_addr: if disk.is_empty() {
                0
            } else {
                disk.as_mut_ptr() as u64
            },
            disk_bytes: (disk.len() * 8) as u64,
            flags: if clear { HVX_DIRTY_CLEAR } else { 0 },
            ..Default::default()
        };
        self.io(HVX_GET_DIRTY, &mut d)?;
        Ok(d)
    }

    /// HVX_HC_GET (M138): append the committed host-call records to `out`.
    pub fn hc_get(&self, out: &mut Vec<u8>) -> io::Result<hvx_hc_io> {
        let mut buf = vec![0u8; HVX_HC_SZ];
        let mut io = hvx_hc_io {
            addr: buf.as_mut_ptr() as u64,
            len: buf.len() as u32,
            ..Default::default()
        };
        self.io(HVX_HC_GET, &mut io)?;
        out.extend_from_slice(&buf[..io.n as usize]);
        Ok(io)
    }

    /// HVX_HC_PUT (M138): stage bytes for the guest.
    pub fn hc_put(&self, p: &[u8]) -> io::Result<()> {
        let mut io = hvx_hc_io {
            addr: p.as_ptr() as u64,
            len: p.len() as u32,
            ..Default::default()
        };
        self.io(HVX_HC_PUT, &mut io)
    }

    /// HVX_HC_GET_STATE (M138): the port's buffers (output, then the unread staged bytes).
    pub fn hc_state(&self) -> io::Result<(hvx_hc_state, Vec<u8>)> {
        let mut buf = vec![0u8; 2 * HVX_HC_SZ];
        let mut st = hvx_hc_state {
            addr: buf.as_mut_ptr() as u64,
            cap: buf.len() as u32,
            ..Default::default()
        };
        self.io(HVX_HC_GET_STATE, &mut st)?;
        buf.truncate((st.out_len + st.in_len) as usize);
        Ok((st, buf))
    }

    /// HVX_GET_CMOS (Milestone 470, tentative number): the CMOS clock's index and bytes.
    pub fn cmos_state(&self) -> io::Result<hvx_cmos> {
        let mut c = hvx_cmos::zeroed();
        self.io(HVX_GET_CMOS, &mut c)?;
        Ok(c)
    }

    /// HVX_GET_EXIT_WINDOW (Milestone 491, tentative number): the counters of the exit window,
    /// and with `ents` the ring's entries from the event `since` on (the newest `ents.capacity()`
    /// at most, oldest first) into `ents`.
    pub fn exit_window(
        &self,
        since: u64,
        ents: Option<&mut Vec<hvx_exitwin_ent>>,
    ) -> io::Result<hvx_exitwin> {
        let mut w = hvx_exitwin::zeroed();
        w.since = since;
        match ents {
            Some(v) => {
                v.clear();
                let cap = v.capacity().min(HVX_EXITWIN_N);
                w.ents = v.as_mut_ptr() as u64;
                w.n = cap as u32;
                self.io(HVX_GET_EXIT_WINDOW, &mut w)?;
                // SAFETY: the module wrote w.n <= cap plain-integer entries
                unsafe { v.set_len((w.n as usize).min(cap)) };
            }
            None => self.io(HVX_GET_EXIT_WINDOW, &mut w)?,
        }
        Ok(w)
    }

    /// HVX_SET_CMOS (Milestone 470, tentative number).
    pub fn cmos_set_state(&self, c: &hvx_cmos) -> io::Result<()> {
        let mut c = *c;
        self.io(HVX_SET_CMOS, &mut c)
    }

    /// HVX_HC_SET_STATE (M138).
    pub fn hc_set_state(&self, st: &hvx_hc_state, bytes: &[u8]) -> io::Result<()> {
        let mut s = *st;
        s.addr = bytes.as_ptr() as u64;
        s.cap = bytes.len() as u32;
        self.io(HVX_HC_SET_STATE, &mut s)
    }
}

/// A file mapped read-only (the kernel, the initramfs, the base disk image).
pub struct Mapped {
    p: *const u8,
    len: usize,
}

// SAFETY: a read-only private mapping, never written
unsafe impl Send for Mapped {}
unsafe impl Sync for Mapped {}

impl Mapped {
    pub fn open(path: &std::path::Path) -> io::Result<Mapped> {
        let f = std::fs::File::open(path)?;
        let len = f.metadata()?.len() as usize;
        if len == 0 {
            return Ok(Mapped {
                p: std::ptr::null(),
                len: 0,
            });
        }
        // SAFETY: a private read-only mapping of a regular file
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                f.as_raw_fd(),
                0,
            )
        };
        if p == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Mapped {
            p: p as *const u8,
            len,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        if self.p.is_null() {
            return &[];
        }
        // SAFETY: mapped with len bytes for the life of self
        unsafe { std::slice::from_raw_parts(self.p, self.len) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        if !self.p.is_null() {
            // SAFETY: our own mapping
            unsafe { libc::munmap(self.p as *mut _, self.len) };
        }
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        // SAFETY: unmapping our own mappings; the fd closes after (OwnedFd)
        unsafe {
            if !self.disk.is_null() {
                libc::munmap(self.disk as *mut _, self.disk_len);
            }
            if !self.mem.is_null() {
                libc::munmap(self.mem as *mut _, self.mem_size);
            }
        }
    }
}
