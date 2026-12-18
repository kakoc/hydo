//! A guest program as `hydo inspect stacks` reads it from the host's copy: its symbols (with
//! Rust's names demangled), its lines (DWARF), its call frame information (`.eh_frame`), and for a
//! Go program its own table of functions (`.gopclntab`), which a stripped Go program keeps too.

use crate::compile::{rd16, rd32, rd64, Elf};
use gimli::{EndianSlice, LittleEndian, UnwindSection};
use std::collections::BTreeMap;

/// A symbol of the program.
#[derive(Clone, Debug)]
pub struct Sym {
    pub addr: u64,
    pub size: u64,
    pub name: String,
}

/// A line table row.
#[derive(Clone, Copy, Debug)]
struct Row {
    addr: u64,
    file: u32,
    line: u32,
    end: bool,
}

/// What hydo knows of one program.
pub struct Program {
    /// The host's file.
    pub host: String,
    pub arch: &'static str,
    /// ET_DYN: loaded at an address the guest kernel chose.
    pub pie: bool,
    /// The lowest link address of an executable PT_LOAD segment: the kernel's `mm->start_code`
    /// less the load bias.
    pub first_vaddr: u64,
    funcs: Vec<Sym>,
    /// The executable sections: address and bytes.
    code: Vec<(u64, Vec<u8>)>,
    objs: Vec<Sym>,
    files: Vec<String>,
    rows: Vec<Row>,
    eh: Vec<u8>,
    eh_addr: u64,
    text_addr: u64,
    pub go: Option<GoTab>,
    /// The debug information's sections (for Go's runtime types).
    pub(crate) dwarf: BTreeMap<&'static str, Vec<u8>>,
}

/// Where a program counter is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub function: Option<String>,
    pub file: Option<String>,
    pub line: Option<u64>,
}

fn cstr_at(b: &[u8], o: usize) -> String {
    let s = b.get(o..).unwrap_or(&[]);
    let e = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf8_lossy(&s[..e]).into_owned()
}

impl Program {
    pub fn load(host: &str) -> Result<Program, String> {
        let data = std::fs::read(host).map_err(|e| format!("{host}: {e}"))?;
        Program::parse(host, data)
    }

    pub fn parse(host: &str, data: Vec<u8>) -> Result<Program, String> {
        let elf = Elf::parse(data).map_err(|e| format!("{host}: {e}"))?;
        let arch = elf.arch()?;
        let b = &elf.data;
        let pie = rd16(b, 16) == Some(3);
        let phoff = rd64(b, 32).unwrap_or(0) as usize;
        let phentsize = rd16(b, 54).unwrap_or(0) as usize;
        let phnum = rd16(b, 56).unwrap_or(0) as usize;
        let mut first_vaddr = u64::MAX;
        for i in 0..phnum {
            let ph = phoff + i * phentsize;
            // PT_LOAD with PF_X
            if rd32(b, ph) == Some(1) && rd32(b, ph + 4).is_some_and(|f| f & 1 != 0) {
                first_vaddr = first_vaddr.min(rd64(b, ph + 16).unwrap_or(u64::MAX));
            }
        }
        let addr_of = |n: &str| {
            elf.sections
                .iter()
                .find(|s| s.name == n)
                .map_or(0, |s| s.addr)
        };
        // the symbol table
        let (mut funcs, mut objs) = (Vec::new(), Vec::new());
        let symtab = elf.section(".symtab")?;
        let strtab = elf.section(".strtab")?;
        for e in symtab.chunks_exact(24) {
            let info = e[4];
            let ty = info & 0xf;
            let value = rd64(e, 8).unwrap_or(0);
            if value == 0 || !(ty == 1 || ty == 2) {
                continue;
            }
            let name = cstr_at(&strtab, rd32(e, 0).unwrap_or(0) as usize);
            if name.is_empty() {
                continue;
            }
            let s = Sym {
                addr: value,
                size: rd64(e, 16).unwrap_or(0),
                name: demangle(&name),
            };
            if ty == 2 {
                funcs.push(s);
            } else {
                objs.push(s);
            }
        }
        funcs.sort_by_key(|s| s.addr);
        objs.sort_by_key(|s| s.addr);
        let mut dwarf = BTreeMap::new();
        for id in [
            gimli::SectionId::DebugAbbrev,
            gimli::SectionId::DebugAddr,
            gimli::SectionId::DebugInfo,
            gimli::SectionId::DebugLine,
            gimli::SectionId::DebugLineStr,
            gimli::SectionId::DebugRanges,
            gimli::SectionId::DebugRngLists,
            gimli::SectionId::DebugStr,
            gimli::SectionId::DebugStrOffsets,
        ] {
            dwarf.insert(id.name(), elf.section(id.name())?);
        }
        // the table's own start of the text is 0 in newer Go programs: then it is `runtime.text`,
        // the start of `.text`
        let go = GoTab::parse(elf.section(".gopclntab")?, addr_of(".text"));
        let code = elf
            .sections
            .iter()
            .filter(|s| s.flags & 4 != 0 && !s.nobits)
            .filter_map(|s| {
                let b = elf
                    .data
                    .get(s.offset as usize..(s.offset + s.size) as usize)?;
                Some((s.addr, b.to_vec()))
            })
            .collect();
        let mut p = Program {
            host: host.to_string(),
            arch,
            pie,
            first_vaddr: if first_vaddr == u64::MAX {
                0
            } else {
                first_vaddr
            },
            funcs,
            code,
            objs,
            files: Vec::new(),
            rows: Vec::new(),
            eh: elf.section(".eh_frame")?,
            eh_addr: addr_of(".eh_frame"),
            text_addr: addr_of(".text"),
            go,
            dwarf,
        };
        if p.go.is_none() {
            p.read_lines();
        }
        Ok(p)
    }

    fn read_lines(&mut self) {
        let sec = &self.dwarf;
        let Ok(sections) = gimli::DwarfSections::load(|id| -> Result<&[u8], ()> {
            Ok(sec.get(id.name()).map(Vec::as_slice).unwrap_or(&[]))
        }) else {
            return;
        };
        let dwarf = sections.borrow(|s| EndianSlice::new(s, LittleEndian));
        let mut files: Vec<String> = Vec::new();
        let mut idx: BTreeMap<String, u32> = BTreeMap::new();
        let mut rows = Vec::new();
        let mut it = dwarf.units();
        while let Ok(Some(h)) = it.next() {
            let Ok(u) = dwarf.unit(h) else { continue };
            let Some(lp) = u.line_program.clone() else {
                continue;
            };
            let mut r = lp.rows();
            while let Ok(Some((hdr, row))) = r.next_row() {
                let file = match row.file(hdr) {
                    Some(f) => {
                        let mut path = String::new();
                        if let Some(d) = f.directory(hdr) {
                            if let Ok(s) = dwarf.attr_string(&u, d) {
                                path.push_str(&s.to_string_lossy());
                            }
                        }
                        if let Ok(s) = dwarf.attr_string(&u, f.path_name()) {
                            let s = s.to_string_lossy();
                            if s.starts_with('/') || path.is_empty() {
                                path = s.into_owned();
                            } else {
                                path = format!("{path}/{s}");
                            }
                        }
                        let n = files.len() as u32;
                        *idx.entry(path.clone()).or_insert_with(|| {
                            files.push(path);
                            n
                        })
                    }
                    None => u32::MAX,
                };
                rows.push(Row {
                    addr: row.address(),
                    file,
                    line: row.line().map(|l| l.get() as u32).unwrap_or(0),
                    end: row.end_sequence(),
                });
            }
        }
        // an end of a sequence sorts before a row that starts at the same address
        rows.sort_by_key(|r| (r.addr, !r.end));
        self.files = files;
        self.rows = rows;
    }

    /// The function (symbol table or Go's table), file and line at `pc` (a link address).
    pub fn place(&self, pc: u64) -> Place {
        if let Some(g) = &self.go {
            if let Some(f) = g.func(pc) {
                return Place {
                    function: Some(g.name(&f)),
                    file: g.file(&f, pc),
                    line: g.line(&f, pc).map(|l| l as u64),
                };
            }
        }
        let function = self.func(pc).map(|s| s.name.clone());
        let i = self.rows.partition_point(|r| r.addr <= pc);
        let (file, line) = match i.checked_sub(1).map(|i| self.rows[i]) {
            Some(r) if !r.end && r.line > 0 => (
                self.files.get(r.file as usize).cloned(),
                Some(r.line as u64),
            ),
            _ => (None, None),
        };
        Place {
            function,
            file,
            line,
        }
    }

    /// The function that holds `pc`: its start and end (link addresses).
    pub fn range(&self, pc: u64) -> Option<(u64, u64)> {
        if let Some(g) = &self.go {
            if let Some(f) = g.func(pc) {
                return Some((f.entry, g.end(&f)));
            }
        }
        let s = self.func(pc)?;
        (s.size > 0).then_some((s.addr, s.addr + s.size))
    }

    /// Whether the code in `[lo, hi)` refers to an address in `[a, b)`. x86_64: a 32-bit
    /// displacement from the instruction's end, as `lea` and `mov` with a `rip`-relative operand
    /// have it in their last four bytes; a heuristic, the bytes are not decoded. arm64: an `adrp`
    /// and the `add` or the load or store that completes its page address.
    pub fn refers(&self, lo: u64, hi: u64, a: u64, b: u64) -> bool {
        if self.arch == "arm64" {
            return self.code.iter().any(|(base, bytes)| {
                let end = base + bytes.len() as u64;
                let (s, e) = (lo.max(*base) & !3, hi.min(end));
                s < e && arm64_refers(s, &bytes[(s - base) as usize..(e - base) as usize], a, b)
            });
        }
        if self.arch != "x86_64" {
            return false;
        }
        for (base, bytes) in &self.code {
            let end = base + bytes.len() as u64;
            let (s, e) = (lo.max(*base), hi.min(end));
            if s >= e {
                continue;
            }
            let c = &bytes[(s - base) as usize..(e - base) as usize];
            for i in 0..c.len().saturating_sub(3) {
                let d = i32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]) as i64;
                let t = (s + i as u64 + 4).wrapping_add(d as u64);
                if a <= t && t < b {
                    return true;
                }
            }
        }
        false
    }

    /// The global variable `addr` is in: its start and end (link addresses).
    pub fn object_range(&self, addr: u64) -> Option<(u64, u64)> {
        let i = self
            .objs
            .partition_point(|s| s.addr <= addr)
            .checked_sub(1)?;
        let s = &self.objs[i];
        (addr < s.addr + s.size.max(1)).then_some((s.addr, s.addr + s.size.max(1)))
    }

    /// The function symbol that holds `pc`.
    pub fn func(&self, pc: u64) -> Option<&Sym> {
        let i = self
            .funcs
            .partition_point(|s| s.addr <= pc)
            .checked_sub(1)?;
        let s = &self.funcs[i];
        // a symbol without a size (`_fini`) holds only addresses of the program's own code: a
        // shared library's addresses are above every symbol of the program
        let inside = || {
            self.code
                .iter()
                .any(|(base, b)| *base <= pc && pc < base + b.len() as u64)
        };
        (pc < s.addr + s.size || (s.size == 0 && inside())).then_some(s)
    }

    /// The global variable that holds `addr`: its name and the offset in it.
    pub fn object(&self, addr: u64) -> Option<(String, u64)> {
        let i = self
            .objs
            .partition_point(|s| s.addr <= addr)
            .checked_sub(1)?;
        let s = &self.objs[i];
        (addr < s.addr + s.size.max(1)).then(|| (s.name.clone(), addr - s.addr))
    }

    /// A global symbol's address by its name (as the table shows it, demangled).
    pub fn symbol(&self, name: &str) -> Option<&Sym> {
        self.objs
            .iter()
            .chain(self.funcs.iter())
            .find(|s| s.name == name)
    }

    /// The canonical frame address and the return address's place at `pc`, from `.eh_frame`:
    /// `(cfa register, cfa offset, return address offset from the cfa, frame pointer offset)`.
    pub fn cfi(&self, pc: u64) -> Option<Cfi> {
        if self.eh.is_empty() {
            return None;
        }
        let eh = gimli::EhFrame::new(&self.eh, LittleEndian);
        let bases = gimli::BaseAddresses::default()
            .set_eh_frame(self.eh_addr)
            .set_text(self.text_addr);
        let mut ctx: Box<gimli::UnwindContext<usize>> = Box::new(gimli::UnwindContext::new());
        let row = eh
            .unwind_info_for_address(&bases, &mut ctx, pc, gimli::EhFrame::cie_from_offset)
            .ok()?;
        let (reg, off) = match row.cfa() {
            gimli::CfaRule::RegisterAndOffset { register, offset } => (register.0, *offset),
            _ => return None,
        };
        let (ra_reg, fp_reg) = if self.arch == "x86_64" {
            (16, 6)
        } else {
            (30, 29)
        };
        let rule = |r: u16| match row.register(gimli::Register(r)) {
            gimli::RegisterRule::Offset(o) => Some(o),
            _ => None,
        };
        Some(Cfi {
            cfa_reg: reg,
            cfa_off: off,
            ra: rule(ra_reg),
            fp: rule(fp_reg),
        })
    }
}

/// One row of call frame information.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cfi {
    pub cfa_reg: u16,
    pub cfa_off: i64,
    /// Where the return address is saved, from the CFA (none: it stays in its register, as
    /// arm64's x30 in a leaf).
    pub ra: Option<i64>,
    /// Where the frame pointer is saved, from the CFA.
    pub fp: Option<i64>,
}

// ---------------------------------------------------------------------------------------- Go

/// Go's table of functions (`.gopclntab`, Go 1.18 and later): each function's entry, name,
/// frame size at each program counter, file and line.
pub struct GoTab {
    d: Vec<u8>,
    quantum: u64,
    nfunc: usize,
    text: u64,
    names: usize,
    cus: usize,
    files: usize,
    pcs: usize,
    funcs: usize,
    /// 120: Go 1.20 and later; 118: 1.18 and 1.19.
    ver: u32,
}

/// One function of Go's table.
#[derive(Clone, Copy, Debug)]
pub struct GoFunc {
    pub entry: u64,
    name: i32,
    pcsp: u32,
    pcfile: u32,
    pcln: u32,
    cu: u32,
}

fn uvarint(b: &[u8], p: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for s in (0..64).step_by(7) {
        let c = *b.get(*p)?;
        *p += 1;
        v |= ((c & 0x7f) as u64) << s;
        if c & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

impl GoTab {
    /// `text`: where the program's text starts, for a table that leaves its own field 0.
    pub fn parse(d: Vec<u8>, text: u64) -> Option<GoTab> {
        let magic = rd32(&d, 0)?;
        let ver = match magic {
            0xffff_fff1 => 120,
            0xffff_fff0 => 118,
            _ => return None,
        };
        if d[7] != 8 {
            return None;
        }
        let w = |i: usize| rd64(&d, 8 + i * 8).map(|v| v as usize);
        Some(GoTab {
            quantum: d[6] as u64,
            nfunc: w(0)?,
            text: match w(2)? as u64 {
                0 => text,
                t => t,
            },
            names: w(3)?,
            cus: w(4)?,
            files: w(5)?,
            pcs: w(6)?,
            funcs: w(7)?,
            ver,
            d,
        })
    }

    /// The function that holds `pc`.
    pub fn func(&self, pc: u64) -> Option<GoFunc> {
        let off = pc.checked_sub(self.text)?;
        let ent = |i: usize| rd32(&self.d, self.funcs + i * 8).map(|v| v as u64);
        let (mut lo, mut hi) = (0usize, self.nfunc);
        if off >= ent(self.nfunc)? {
            return None;
        }
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if ent(mid)? <= off {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        if ent(lo)? > off {
            return None;
        }
        let fo = self.funcs + rd32(&self.d, self.funcs + lo * 8 + 4)? as usize;
        let r = |o: usize| rd32(&self.d, fo + o);
        Some(GoFunc {
            entry: self.text + r(0)? as u64,
            name: r(4)? as i32,
            pcsp: r(16)?,
            pcfile: r(20)?,
            pcln: r(24)?,
            cu: r(32)?,
        })
    }

    /// Where a function ends: the next function's entry.
    pub fn end(&self, f: &GoFunc) -> u64 {
        let ent = |i: usize| rd32(&self.d, self.funcs + i * 8).map(|v| v as u64);
        let off = f.entry - self.text;
        let (mut lo, mut hi) = (0usize, self.nfunc);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if ent(mid).unwrap_or(u64::MAX) <= off {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        self.text + ent(lo + 1).unwrap_or(off + 1)
    }

    pub fn name(&self, f: &GoFunc) -> String {
        cstr_at(&self.d, self.names + f.name as usize)
    }

    /// The value of one of a function's tables (`pcsp`, `pcfile`, `pcln`) at `pc`.
    fn value(&self, f: &GoFunc, table: u32, pc: u64) -> Option<i64> {
        if table == 0 {
            return None;
        }
        let mut p = self.pcs + table as usize;
        let (mut val, mut at, mut first) = (-1i64, f.entry, true);
        loop {
            let uv = uvarint(&self.d, &mut p)?;
            if uv == 0 && !first {
                return None;
            }
            first = false;
            let delta = if uv & 1 != 0 {
                !((uv >> 1) as i64)
            } else {
                (uv >> 1) as i64
            };
            val += delta;
            at += uvarint(&self.d, &mut p)? * self.quantum;
            if pc < at {
                return Some(val);
            }
        }
    }

    /// The frame's size at `pc`: how far the stack pointer is below its value at the entry.
    pub fn sp_delta(&self, f: &GoFunc, pc: u64) -> Option<i64> {
        self.value(f, f.pcsp, pc)
    }

    pub fn line(&self, f: &GoFunc, pc: u64) -> Option<i64> {
        self.value(f, f.pcln, pc)
    }

    pub fn file(&self, f: &GoFunc, pc: u64) -> Option<String> {
        let i = self.value(f, f.pcfile, pc)?;
        let o = rd32(&self.d, self.cus + (f.cu as usize + i as usize) * 4)?;
        (o != u32::MAX).then(|| cstr_at(&self.d, self.files + o as usize))
    }

    pub fn version(&self) -> u32 {
        self.ver
    }
}

// ------------------------------------------------------------------------------ Rust's names

/// A Rust legacy-mangled name (`_ZN4bank7journal17h0123456789abcdefE`) as `bank::journal`, a
/// C++ name as its qualified name (Milestone 466, [`cpp_name`]); other names unchanged.
pub fn demangle(s: &str) -> String {
    let r = rust_legacy(s);
    if r != s || !s.starts_with("_Z") {
        return r;
    }
    cpp_name(s).unwrap_or(r)
}

/// Milestone 466: the qualified name of a C++ symbol (the Itanium ABI's mangling), without the
/// parameter types and with each template's arguments as `<…>`: `_ZN9IB_thread5startEv` is
/// `IB_thread::start`, `_ZNKSt6vectorIiSaIiEE4sizeEv` is `std::vector<…>::size`. None for a
/// form it does not know; then the symbol keeps its mangled name.
pub fn cpp_name(s: &str) -> Option<String> {
    let (body, suffix) = match s.find('.') {
        Some(i) => (&s[..i], &s[i..]),
        None => (s, ""),
    };
    let mut p = Cpp {
        b: body.as_bytes(),
        i: 2,
        subs: Vec::new(),
        depth: 0,
    };
    let name = p.name()?;
    Some(format!("{name}{suffix}"))
}

/// The state of [`cpp_name`]'s reading: the bytes, the place, and the substitution candidates
/// (`S_`, `S0_`, ...) in their order, a name's text or `?` for a type.
struct Cpp<'a> {
    b: &'a [u8],
    i: usize,
    subs: Vec<String>,
    depth: u32,
}

impl Cpp<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn at(&self, k: usize) -> Option<u8> {
        self.b.get(self.i + k).copied()
    }

    fn eat(&mut self, c: u8) -> bool {
        let y = self.peek() == Some(c);
        self.i += usize::from(y);
        y
    }

    fn num(&mut self) -> Option<usize> {
        let st = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        std::str::from_utf8(&self.b[st..self.i]).ok()?.parse().ok()
    }

    /// `<len><identifier>`.
    fn source(&mut self) -> Option<String> {
        let n = self.num()?;
        let id = self.b.get(self.i..self.i + n)?;
        self.i += n;
        let id = std::str::from_utf8(id).ok()?;
        Some(if id.starts_with("_GLOBAL__N") {
            "(anonymous namespace)".into()
        } else {
            id.to_string()
        })
    }

    /// `S_`, `S<base 36>_`, or one of the abbreviations; the `S` is read.
    fn substitution(&mut self) -> Option<String> {
        let abbr = match self.peek()? {
            b'a' => Some("std::allocator"),
            b'b' => Some("std::basic_string"),
            b's' => Some("std::string"),
            b'i' => Some("std::istream"),
            b'o' => Some("std::ostream"),
            b'd' => Some("std::iostream"),
            _ => None,
        };
        if let Some(a) = abbr {
            self.i += 1;
            return Some(a.into());
        }
        let mut n = 0usize;
        let mut any = false;
        loop {
            let c = self.peek()?;
            self.i += 1;
            match c {
                b'_' => break,
                b'0'..=b'9' => n = n * 36 + (c - b'0') as usize,
                b'A'..=b'Z' => n = n * 36 + (c - b'A') as usize + 10,
                _ => return None,
            }
            any = true;
        }
        self.subs.get(if any { n + 1 } else { 0 }).cloned()
    }

    /// An operator's name (`cl` is `operator()`).
    fn operator(&mut self) -> Option<String> {
        let code = std::str::from_utf8(self.b.get(self.i..self.i + 2)?).ok()?;
        let op = match code {
            "cl" => "()",
            "ix" => "[]",
            "aS" => "=",
            "eq" => "==",
            "ne" => "!=",
            "lt" => "<",
            "gt" => ">",
            "le" => "<=",
            "ge" => ">=",
            "pl" => "+",
            "mi" => "-",
            "ml" => "*",
            "dv" => "/",
            "pt" => "->",
            "de" => "*",
            "ls" => "<<",
            "rs" => ">>",
            "nw" => " new",
            "dl" => " delete",
            "pp" => "++",
            "mm" => "--",
            "cv" => {
                self.i += 2;
                self.ty()?;
                return Some("operator conversion".into());
            }
            _ => return None,
        };
        self.i += 2;
        Some(format!("operator{op}"))
    }

    /// One component of a name; `last` is the component before it (a constructor's class).
    fn unqualified(&mut self, last: Option<&str>) -> Option<String> {
        let base = |l: Option<&str>| -> Option<String> {
            let l = l?;
            Some(l.split('<').next().unwrap_or(l).to_string())
        };
        match self.peek()? {
            b'0'..=b'9' => self.source(),
            b'C' => {
                self.i += 1;
                self.eat(b'I');
                self.i += 1;
                base(last)
            }
            b'D' if matches!(self.at(1), Some(b'0'..=b'5')) => {
                self.i += 2;
                Some(format!("~{}", base(last)?))
            }
            b'L' => {
                self.i += 1;
                self.unqualified(last)
            }
            b'U' if self.at(1) == Some(b'l') => {
                // a lambda: Ul <parameter types> E [<n>] _
                self.i += 2;
                while self.peek()? != b'E' {
                    self.ty()?;
                }
                self.i += 1;
                self.num();
                self.eat(b'_').then(|| "{lambda}".to_string())
            }
            b'a'..=b'z' => self.operator(),
            _ => None,
        }
    }

    /// A name: nested (`N ... E`), local (`Z ... E`), in `std::`, a substitution, or plain; with
    /// its template's arguments.
    fn name(&mut self) -> Option<String> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let r = match self.peek()? {
            b'N' => self.nested(),
            b'Z' => {
                // a local name: the function, its parameter types, then the entity's name
                self.i += 1;
                let f = self.name()?;
                while self.peek()? != b'E' {
                    self.ty()?;
                }
                self.i += 1;
                if self.eat(b's') {
                    return Some(format!("{f}::string literal"));
                }
                let n = self.name()?;
                if self.eat(b'_') {
                    self.num();
                }
                Some(format!("{f}::{n}"))
            }
            b'S' if self.at(1) == Some(b't') => {
                self.i += 2;
                let u = format!("std::{}", self.unqualified(None)?);
                self.subs.push(u.clone());
                self.template(u)
            }
            b'S' => {
                self.i += 1;
                let u = self.substitution()?;
                if self.peek() == Some(b'I') {
                    self.template(u)
                } else {
                    Some(u)
                }
            }
            _ => {
                let u = self.unqualified(None)?;
                if self.peek() == Some(b'I') {
                    self.subs.push(u.clone());
                }
                self.template(u)
            }
        };
        self.depth -= 1;
        r
    }

    /// `u` with its template's arguments when they follow.
    fn template(&mut self, u: String) -> Option<String> {
        if self.peek() != Some(b'I') {
            return Some(u);
        }
        self.args()?;
        let t = format!("{u}<…>");
        self.subs.push(t.clone());
        Some(t)
    }

    /// `N [r][V][K][R|O] <components> E`; each prefix is a substitution candidate.
    fn nested(&mut self) -> Option<String> {
        self.i += 1;
        while matches!(self.peek()?, b'r' | b'V' | b'K' | b'R' | b'O') {
            self.i += 1;
        }
        let mut parts: Vec<String> = Vec::new();
        loop {
            match self.peek()? {
                b'E' => {
                    self.i += 1;
                    break;
                }
                b'S' if self.at(1) == Some(b't') => {
                    self.i += 2;
                    parts.push("std".into());
                    continue;
                }
                b'S' => {
                    self.i += 1;
                    parts = vec![self.substitution()?];
                    continue;
                }
                b'I' => {
                    self.args()?;
                    let l = parts.pop()?;
                    parts.push(format!("{l}<…>"));
                }
                b'T' => {
                    self.param()?;
                    parts.push("T".into());
                }
                _ => {
                    let u = self.unqualified(parts.last().map(String::as_str))?;
                    parts.push(u);
                }
            }
            // a prefix, unless the name ends here (a function's own name is no candidate)
            if self.peek() != Some(b'E') {
                self.subs.push(parts.join("::"));
            }
        }
        (!parts.is_empty()).then(|| parts.join("::"))
    }

    /// `T_` or `T<n>_`, a template's parameter.
    fn param(&mut self) -> Option<()> {
        self.i += 1;
        self.num();
        self.eat(b'_').then_some(())
    }

    /// `I <arguments> E`.
    fn args(&mut self) -> Option<()> {
        self.i += 1;
        while self.peek()? != b'E' {
            self.arg()?;
        }
        self.i += 1;
        Some(())
    }

    fn arg(&mut self) -> Option<()> {
        match self.peek()? {
            b'L' => self.literal(),
            b'X' => {
                // an expression: skipped by its brackets
                self.i += 1;
                self.skip_to_e()
            }
            b'J' => {
                self.i += 1;
                while self.peek()? != b'E' {
                    self.arg()?;
                }
                self.i += 1;
                Some(())
            }
            _ => self.ty(),
        }
    }

    /// `L <type> <value> E` or `L _Z <encoding> E`.
    fn literal(&mut self) -> Option<()> {
        self.i += 1;
        if self.peek() == Some(b'_') && self.at(1) == Some(b'Z') {
            self.i += 2;
            self.name()?;
            while self.peek()? != b'E' {
                self.ty()?;
            }
            self.i += 1;
            return Some(());
        }
        self.ty()?;
        while self.peek()? != b'E' {
            self.i += 1;
        }
        self.i += 1;
        Some(())
    }

    /// Bytes up to the `E` that closes the construct just opened, by counting the openers.
    fn skip_to_e(&mut self) -> Option<()> {
        let mut n = 1;
        while n > 0 {
            match self.peek()? {
                b'0'..=b'9' => {
                    self.source()?;
                    continue;
                }
                b'E' => n -= 1,
                b'I' | b'N' | b'X' | b'L' | b'J' | b'F' => n += 1,
                _ => {}
            }
            self.i += 1;
        }
        Some(())
    }

    /// A type, skipped, with its substitution candidates in their order.
    fn ty(&mut self) -> Option<()> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let c = self.peek()?;
        let r = match c {
            b'v' | b'w' | b'b' | b'c' | b'a' | b'h' | b's' | b't' | b'i' | b'j' | b'l' | b'm'
            | b'x' | b'y' | b'n' | b'o' | b'f' | b'd' | b'e' | b'g' | b'z' => {
                self.i += 1;
                Some(())
            }
            b'u' => {
                self.i += 1;
                self.source()?;
                self.subs.push("?".into());
                Some(())
            }
            b'D' => {
                let k = self.at(1)?;
                self.i += 2;
                match k {
                    b'p' => {
                        self.ty()?;
                        self.subs.push("?".into());
                    }
                    b't' | b'T' => {
                        self.skip_to_e()?;
                        self.subs.push("?".into());
                    }
                    b'F' => {
                        self.num();
                        self.eat(b'b');
                        self.eat(b'_');
                    }
                    _ => {}
                }
                Some(())
            }
            b'P' | b'R' | b'O' | b'C' | b'G' => {
                self.i += 1;
                self.ty()?;
                self.subs.push("?".into());
                Some(())
            }
            b'r' | b'V' | b'K' => {
                while matches!(self.peek()?, b'r' | b'V' | b'K') {
                    self.i += 1;
                }
                self.ty()?;
                self.subs.push("?".into());
                Some(())
            }
            b'F' => {
                self.i += 1;
                self.eat(b'Y');
                while self.peek()? != b'E' {
                    if matches!(self.peek()?, b'R' | b'O') && self.at(1) == Some(b'E') {
                        self.i += 1;
                        continue;
                    }
                    self.ty()?;
                }
                self.i += 1;
                self.subs.push("?".into());
                Some(())
            }
            b'A' => {
                self.i += 1;
                if self.peek()?.is_ascii_digit() {
                    self.num();
                } else if self.peek()? != b'_' {
                    return None;
                }
                if !self.eat(b'_') {
                    return None;
                }
                self.ty()?;
                self.subs.push("?".into());
                Some(())
            }
            b'M' => {
                self.i += 1;
                self.ty()?;
                self.ty()?;
                self.subs.push("?".into());
                Some(())
            }
            b'T' => {
                self.param()?;
                self.subs.push("?".into());
                if self.peek() == Some(b'I') {
                    self.args()?;
                    self.subs.push("?".into());
                }
                Some(())
            }
            b'S' if self.at(1) == Some(b't') => self.name().map(|_| ()),
            b'S' => {
                self.i += 1;
                let s = self.substitution()?;
                if self.peek() == Some(b'I') {
                    self.template(s)?;
                }
                Some(())
            }
            b'N' | b'Z' | b'0'..=b'9' => {
                let n = self.name()?;
                // a class's name is a candidate once (a template's both forms, by `name`)
                if self.subs.last() != Some(&n) {
                    self.subs.push(n);
                }
                Some(())
            }
            _ => None,
        };
        self.depth -= 1;
        r
    }
}

fn rust_legacy(s: &str) -> String {
    let Some(mut r) = s.strip_prefix("_ZN") else {
        return s.to_string();
    };
    let mut parts: Vec<String> = Vec::new();
    loop {
        if let Some(rest) = r.strip_prefix('E') {
            if !rest.is_empty() && !rest.starts_with('.') {
                return s.to_string();
            }
            break;
        }
        let n: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
        let Ok(len) = n.parse::<usize>() else {
            return s.to_string();
        };
        r = &r[n.len()..];
        let Some(id) = r.get(..len) else {
            return s.to_string();
        };
        parts.push(id.to_string());
        r = &r[len..];
    }
    if parts.last().is_some_and(|h| {
        h.len() == 17 && h.starts_with('h') && h[1..].chars().all(|c| c.is_ascii_hexdigit())
    }) {
        parts.pop();
    }
    let unesc = |p: &str| -> String {
        let p = p
            .strip_prefix("_$")
            .map(|x| format!("${x}"))
            .unwrap_or(p.to_string());
        let mut o = p.replace("..", "::");
        for (a, b) in [
            ("$SP$", "@"),
            ("$BP$", "*"),
            ("$RF$", "&"),
            ("$LT$", "<"),
            ("$GT$", ">"),
            ("$LP$", "("),
            ("$RP$", ")"),
            ("$C$", ","),
            ("$u7e$", "~"),
            ("$u20$", " "),
            ("$u27$", "'"),
            ("$u3d$", "="),
            ("$u5b$", "["),
            ("$u5d$", "]"),
            ("$u7b$", "{"),
            ("$u7d$", "}"),
            ("$u3b$", ";"),
            ("$u2b$", "+"),
            ("$u22$", "\""),
        ] {
            o = o.replace(a, b);
        }
        o
    };
    parts
        .iter()
        .map(|p| unesc(p))
        .collect::<Vec<_>>()
        .join("::")
}

/// arm64 code at `pc` that forms an address in `[a, b)`: an `adrp` into a register, then an
/// `add` of an immediate to it, or a load or a store with an unsigned offset from it.
pub fn arm64_refers(pc: u64, code: &[u8], a: u64, b: u64) -> bool {
    let mut page: [Option<u64>; 32] = [None; 32];
    for (i, w) in code.chunks_exact(4).enumerate() {
        let insn = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        let at = pc + i as u64 * 4;
        let rd = (insn & 31) as usize;
        let rn = ((insn >> 5) & 31) as usize;
        if insn & 0x9f00_0000 == 0x9000_0000 {
            // adrp: a 21-bit signed number of 4 KiB pages from this instruction's page
            let imm = (((insn >> 5) & 0x7ffff) << 2 | ((insn >> 29) & 3)) as u64;
            let imm = ((imm << 43) as i64 >> 43) << 12;
            page[rd] = Some((at & !0xfff).wrapping_add(imm as u64));
            continue;
        }
        let Some(p) = page[rn] else { continue };
        let t = if insn & 0xff80_0000 == 0x9100_0000 {
            // add (immediate, 64 bits), its immediate shifted by 12 when bit 22 is set
            let imm = ((insn >> 10) & 0xfff) as u64;
            Some(
                p + if insn & (1 << 22) != 0 {
                    imm << 12
                } else {
                    imm
                },
            )
        } else if insn & 0x3b00_0000 == 0x3900_0000 {
            // a load or a store with an unsigned offset, scaled by its size
            Some(p + ((((insn >> 10) & 0xfff) as u64) << (insn >> 30)))
        } else {
            None
        };
        if t.is_some_and(|t| a <= t && t < b) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arm64_code_refers_to_a_variable_by_adrp_and_add_or_a_load() {
        let enc = |v: &[u32]| v.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        // at 0x400100: adrp x1, 0x412000 (18 pages up); add x1, x1, #0x48
        let pages = 0x12u32;
        let adrp = 0x9000_0001 | (pages & 3) << 29 | (pages >> 2) << 5;
        let add = 0x9100_0000 | 0x48 << 10 | 1 << 5 | 1;
        let code = enc(&[adrp, add]);
        assert!(arm64_refers(0x400100, &code, 0x412040, 0x412050));
        assert!(!arm64_refers(0x400100, &code, 0x412050, 0x412060));
        // ldr x2, [x1, #0x10] (64 bits, the offset scaled by 8)
        let ldr = 0xf940_0000 | 2 << 10 | 1 << 5 | 2;
        assert!(arm64_refers(
            0x400100,
            &enc(&[adrp, ldr]),
            0x412010,
            0x412018
        ));
        // an add from another register does not count
        let add_x2 = 0x9100_0000 | 0x48 << 10 | 2 << 5 | 1;
        assert!(!arm64_refers(
            0x400100,
            &enc(&[adrp, add_x2]),
            0x412040,
            0x412050
        ));
    }

    #[test]
    fn rust_names() {
        assert_eq!(
            demangle("_ZN4bank7journal17h0123456789abcdefE"),
            "bank::journal"
        );
        assert_eq!(
            demangle("_ZN3std4sync5mutex14Mutex$LT$T$GT$4lock17h00000000000000aaE"),
            "std::sync::mutex::Mutex<T>::lock"
        );
        assert_eq!(demangle("main.worker"), "main.worker");
        assert_eq!(demangle("_ZN3fooE"), "foo");
    }

    /// Milestone 466: C++ names, as mysqld's frames need them.
    #[test]
    fn cpp_names() {
        for (m, want) in [
            ("_ZN9IB_thread5startEv", "IB_thread::start"),
            ("_Z28log_start_background_threadsR5log_t", "log_start_background_threads"),
            ("_ZNK3Foo3getEv", "Foo::get"),
            ("_ZN3FooC2Ev", "Foo::Foo"),
            ("_ZN3FooD0Ev", "Foo::~Foo"),
            ("_ZN3Foo3barEv.cold", "Foo::bar.cold"),
            ("_ZNKSt6vectorIiSaIiEE4sizeEv", "std::vector<…>::size"),
            (
                "_ZNSt6thread11_State_implINS_8_InvokerISt5tupleIJ15Detached_threadPFvP5log_tES5_EEEEE6_M_runEv",
                "std::thread::_State_impl<…>::_M_run",
            ),
            ("_ZN15Detached_threadclIPFvP5log_tEJS3_EEEvOT_DpOT0_", "Detached_thread::operator()<…>"),
            ("_ZN12_GLOBAL__N_14workEv", "(anonymous namespace)::work"),
            ("_ZZ4mainE5count", "main::count"),
            ("_ZN2os6thread3runIiEEvT_", "os::thread::run<…>"),
            ("_ZNS_3fooEv", "_ZNS_3fooEv"),
        ] {
            assert_eq!(demangle(m), want, "{m}");
        }
        // what is no C++ name stays
        assert_eq!(demangle("_Zfoo"), "_Zfoo");
        assert_eq!(demangle("times"), "times");
    }

    #[test]
    fn go_pcvalue_tables() {
        // a table of two functions at text 0x1000: f0 [0x1000,0x1010), f1 [0x1010,0x1030)
        let mut d = vec![0u8; 0x400];
        d[0..4].copy_from_slice(&0xffff_fff1u32.to_le_bytes());
        d[6] = 1;
        d[7] = 8;
        let w = |d: &mut Vec<u8>, i: usize, v: u64| {
            d[8 + i * 8..16 + i * 8].copy_from_slice(&v.to_le_bytes())
        };
        // nfunc, nfiles, text, names, cus, files, pcs, funcs
        for (i, v) in [2u64, 1, 0x1000, 0x100, 0x140, 0x160, 0x180, 0x200]
            .into_iter()
            .enumerate()
        {
            w(&mut d, i, v);
        }
        d[0x100..0x108].copy_from_slice(b"main.f0\0");
        d[0x108..0x110].copy_from_slice(b"main.f1\0");
        // the cu table: file 0 at offset 0 of the file names
        d[0x140..0x144].copy_from_slice(&0u32.to_le_bytes());
        d[0x160..0x168].copy_from_slice(b"/x.go\0\0\0");
        // pcsp of f1: value 0 for 4 bytes, then 24 for the rest (deltas +1, then +24)
        // uv = zigzag: +1 -> 2, +24 -> 48; pc deltas 4 and 0x1c
        d[0x181..0x186].copy_from_slice(&[2, 4, 48, 0x1c, 0]);
        // pcln of f1: line 7 for all (+8 from -1 -> uv 16), pc delta 0x20
        d[0x190..0x193].copy_from_slice(&[16, 0x20, 0]);
        // pcfile of f1: file 0 (+1 -> 2)
        d[0x1a0..0x1a3].copy_from_slice(&[2, 0x20, 0]);
        // functab: (entryoff, funcoff) x 3
        let ft = [(0u32, 0x40u32), (0x10, 0x80), (0x30, 0)];
        for (i, (e, f)) in ft.iter().enumerate() {
            d[0x200 + i * 8..0x204 + i * 8].copy_from_slice(&e.to_le_bytes());
            d[0x204 + i * 8..0x208 + i * 8].copy_from_slice(&f.to_le_bytes());
        }
        // _func of f1 at funcs + 0x80
        let f = 0x280;
        d[f..f + 4].copy_from_slice(&0x10u32.to_le_bytes());
        d[f + 4..f + 8].copy_from_slice(&8u32.to_le_bytes());
        d[f + 16..f + 20].copy_from_slice(&1u32.to_le_bytes());
        d[f + 20..f + 24].copy_from_slice(&0x20u32.to_le_bytes());
        d[f + 24..f + 28].copy_from_slice(&0x10u32.to_le_bytes());
        let g = GoTab::parse(d.clone(), 0).unwrap();
        // a table whose own text field is 0 takes the section's
        let mut z = d;
        z[8 + 16..8 + 24].copy_from_slice(&0u64.to_le_bytes());
        let gz = GoTab::parse(z, 0x1000).unwrap();
        assert_eq!(gz.func(0x1015).map(|f| f.entry), Some(0x1010));
        let fun = g.func(0x1015).unwrap();
        assert_eq!(fun.entry, 0x1010);
        assert_eq!(g.name(&fun), "main.f1");
        assert_eq!(g.sp_delta(&fun, 0x1011), Some(0));
        assert_eq!(g.sp_delta(&fun, 0x1020), Some(24));
        assert_eq!(g.line(&fun, 0x1020), Some(7));
        assert_eq!(g.file(&fun, 0x1020).as_deref(), Some("/x.go"));
        assert!(g.func(0x1030).is_none());
        assert!(g.func(0xfff).is_none());
    }
}
