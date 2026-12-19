//! Milestone 489 (tentative number): programs that gather entropy from the clock, found before
//! the first run.
//!
//! Some programs seed their random generator from CPU jitter: they time short pieces of work
//! with the clock and test the differences when they start. Each read of the guest's clock moves
//! it by the same step unless the manifest has `guest.clock_jitter: true` (Milestones 454 and
//! 481), so the tests fail and the program stops at its start:
//!
//! - AWS-LC's CPU jitter source (jitterentropy), which recent AWS-LC uses at the first draw of
//!   randomness also outside FIPS mode (Rust's `aws-lc-rs`, rustls' default provider). It calls
//!   `abort()` without a message (status 134).
//! - Go's FIPS mode from Go 1.26 (`GOFIPS140` at the build, or `GODEBUG=fips140=on` or `only`),
//!   whose entropy source panics with "failed to obtain initial entropy".
//!
//! [`scan_reader`] reads a program file once, as a stream of at most [`MAX_SCAN`] bytes, for the
//! markers of both. `hydo build --check` names each program that has one when the manifest lacks
//! the key ([`warnings`]); `hydo onboard --auto` and `hydo compose` set the key in a manifest
//! they write. The diagnosis after a failed run (hydo-cli's `inspect::entropy`, Milestone 481)
//! reads the same markers.

use crate::oci::OciService;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};

/// What a program file carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carries {
    /// jitterentropy's functions (`jent_entropy_init`) or its source files' names.
    Jitter,
    /// A Go program of Go 1.26 or later in FIPS mode.
    GoFips,
    /// AWS-LC without its symbols (a stripped program): its source paths only.
    AwsLc,
}

impl Carries {
    /// The words a warning or a comment uses for a program that carries it.
    pub fn what(self) -> &'static str {
        match self {
            Carries::Jitter => {
                "carries AWS-LC's CPU jitter entropy source (jitterentropy), which recent AWS-LC \
                 uses at the first draw of randomness also outside FIPS mode"
            }
            Carries::GoFips => {
                "is a Go program in FIPS mode (GOFIPS140 or GODEBUG=fips140=on), whose entropy \
                 source times work with the clock"
            }
            Carries::AwsLc => {
                "carries AWS-LC (its symbols are stripped), whose recent versions seed their \
                 random generator from CPU jitter at the first use"
            }
        }
    }

    /// The short name in the `--check` line and in a manifest's comment.
    pub fn short(self) -> &'static str {
        match self {
            Carries::Jitter => "AWS-LC's CPU jitter entropy source",
            Carries::GoFips => "the entropy source of Go's FIPS mode",
            Carries::AwsLc => "AWS-LC, whose recent versions use a CPU jitter entropy source",
        }
    }

    /// The stronger of two findings: the jitter source, then Go's FIPS mode, then AWS-LC alone.
    pub fn rank(self) -> u8 {
        match self {
            Carries::Jitter => 0,
            Carries::GoFips => 1,
            Carries::AwsLc => 2,
        }
    }
}

/// The most bytes of one program file that [`scan_reader`] reads.
pub const MAX_SCAN: u64 = 512 << 20;

/// The first words of every warning of [`warnings`], which `hydo onboard --auto` looks for in
/// `hydo build --check`'s output.
pub const MARK: &str = "programs that gather entropy from the clock: ";

/// jitterentropy's start function, in every AWS-LC that has the source (`jent_entropy_init`,
/// `jent_entropy_init_ex`, and with AWS-LC's prefix `aws_lc_0_48_0_jent_entropy_init_ex`).
const JENT: &[&[u8]] = &[b"jent_entropy_init", b"jitterentropy-base.c"];

/// Source paths that AWS-LC and its Rust crates leave in a program, also in a stripped one.
const AWS_LC: &[&[u8]] = &[b"aws-lc-sys-", b"aws-lc-rs-", b"/aws-lc/crypto/"];

/// The start of Go's build information (Go 1.18 and later).
const GO_BUILDINF: &[u8] = b"\xff Go buildinf:";

/// The lines of Go's build information that set its FIPS mode.
const GO_FIPS: &[u8] = b"\tGOFIPS140=";
const GO_GODEBUG: &[u8] = b"\tDefaultGODEBUG=";

/// The bytes kept from one block to the next, so a marker or a line of Go's build information
/// that a block's end cuts is read whole in the next one.
const OVERLAP: usize = 512;

fn find_bytes(hay: &[u8], needle: &[u8]) -> Option<usize> {
    let (&first, rest) = needle.split_first()?;
    let mut i = 0;
    while let Some(off) = hay[i..].iter().position(|&b| b == first) {
        let at = i + off;
        if hay[at + 1..].starts_with(rest) {
            return Some(at);
        }
        i = at + 1;
    }
    None
}

/// Whether a `GODEBUG` value turns Go's FIPS mode on.
pub fn godebug_fips(v: &str) -> bool {
    v.split(',')
        .any(|s| matches!(s.trim(), "fips140=on" | "fips140=only"))
}

/// What one read of a program has found so far.
#[derive(Default)]
struct Seen {
    jent: bool,
    aws_lc: bool,
    go: bool,
    /// Go's version, (1, 27) for go1.27.3; None when the build information does not name it.
    go_version: Option<(u32, u32)>,
    /// `GOFIPS140=<value>` of Go's build information.
    gofips: Option<String>,
    /// `DefaultGODEBUG` of Go's build information turns FIPS mode on.
    default_fips: bool,
}

/// The value of a line of Go's build information at `at` (after `key`), when the line ends in
/// `w`.
fn line_value(w: &[u8], at: usize, key: &[u8]) -> Option<String> {
    let start = at + key.len();
    let end = w[start..].iter().position(|&b| b == b'\n')?;
    Some(String::from_utf8_lossy(&w[start..start + end]).into_owned())
}

/// Go's version from the build information that starts at `at` in `w` (Go 1.18's layout: the
/// flags at 15, and with flag 2 the version as a length-prefixed string at 32).
fn go_version(w: &[u8], at: usize) -> Option<(u32, u32)> {
    let h = w.get(at..at + 64)?;
    if h[15] & 2 == 0 {
        return None;
    }
    let n = h[32] as usize;
    let s = std::str::from_utf8(w.get(at + 33..at + 33 + n)?).ok()?;
    let s = s.strip_prefix("go")?;
    let mut parts = s.split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

impl Seen {
    fn look(&mut self, w: &[u8]) {
        if !self.jent && JENT.iter().any(|m| find_bytes(w, m).is_some()) {
            self.jent = true;
        }
        if !self.aws_lc && AWS_LC.iter().any(|m| find_bytes(w, m).is_some()) {
            self.aws_lc = true;
        }
        if let Some(at) = find_bytes(w, GO_BUILDINF) {
            self.go = true;
            if self.go_version.is_none() {
                self.go_version = go_version(w, at);
            }
        }
        if self.gofips.is_none() {
            if let Some(at) = find_bytes(w, GO_FIPS) {
                self.gofips = line_value(w, at, GO_FIPS);
            }
        }
        if !self.default_fips {
            if let Some(at) = find_bytes(w, GO_GODEBUG) {
                self.default_fips = line_value(w, at, GO_GODEBUG).is_some_and(|v| godebug_fips(&v));
            }
        }
    }

    fn result(&self, env_fips: bool) -> Option<Carries> {
        if self.jent {
            return Some(Carries::Jitter);
        }
        // Go 1.26 added the entropy source that times work; the frozen module v1.0.0 (Go 1.24)
        // seeds from the kernel
        let new_go = self.go_version.is_none_or(|v| v >= (1, 26));
        let module = self.gofips.as_deref().unwrap_or("");
        let fips = (!module.is_empty() && module != "off") || self.default_fips || env_fips;
        if self.go && new_go && fips && module != "v1.0.0" {
            return Some(Carries::GoFips);
        }
        self.aws_lc.then_some(Carries::AwsLc)
    }
}

/// What the program read from `r` carries, reading at most [`MAX_SCAN`] bytes: None for a file
/// that is no ELF program or carries none. `env_fips`: the program runs with `GODEBUG`'s FIPS
/// mode on.
pub fn scan_reader(r: &mut dyn Read, env_fips: bool) -> std::io::Result<Option<Carries>> {
    let mut r = r.take(MAX_SCAN);
    let mut head = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        let n = r.read(&mut head[got..])?;
        if n == 0 {
            return Ok(None);
        }
        got += n;
    }
    if &head != b"\x7fELF" {
        return Ok(None);
    }
    let mut seen = Seen::default();
    let mut w: Vec<u8> = head.to_vec();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        w.extend_from_slice(&buf[..n]);
        seen.look(&w);
        if seen.jent {
            break;
        }
        let keep = w.len().min(OVERLAP);
        w.drain(..w.len() - keep);
    }
    if !seen.jent {
        seen.look(&w);
    }
    Ok(seen.result(env_fips))
}

/// [`scan_reader`] on bytes in memory.
pub fn carries(bytes: &[u8]) -> Option<Carries> {
    scan_reader(&mut std::io::Cursor::new(bytes), false)
        .ok()
        .flatten()
}

/// [`scan_reader`] on a file of the host, None when it cannot be read.
pub fn scan_file(p: &Path, env_fips: bool) -> Option<Carries> {
    let mut f = std::fs::File::open(p).ok()?;
    scan_reader(&mut f, env_fips).ok().flatten()
}

/// The words of a command line that may name a program, with simple quotes removed: no option,
/// no assignment, at most 8.
pub fn command_words(cmd: &str) -> Vec<String> {
    cmd.split_whitespace()
        .map(|w| w.trim_matches(|c| c == '\'' || c == '"').to_string())
        .filter(|w| !w.is_empty() && !w.starts_with('-') && !w.contains('='))
        .take(8)
        .collect()
}

/// One program that gathers entropy from the clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Where the manifest names it: `services: api` or `root.files`.
    pub owner: String,
    /// Its path in the guest (an image service's: in its image).
    pub program: String,
    pub what: Carries,
}

/// Whether the manifest's own text turns Go's FIPS mode on somewhere: a `GODEBUG` with
/// `fips140=on` or `only` in an environment, a command or the workload.
fn manifest_fips(m: &Value) -> bool {
    let t = m.to_string();
    t.contains("fips140=on") || t.contains("fips140=only")
}

/// The most `root.files` entries that [`find`] reads.
const MAX_ROOT_FILES: usize = 64;

/// The host file of each `root.files` entry with its guest path, at most [`MAX_ROOT_FILES`].
fn root_files(m: &Value, manifest_path: &str) -> Vec<(PathBuf, String)> {
    let mdir = Path::new(manifest_path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let files = m
        .get("root")
        .and_then(|r| r.get("files"))
        .and_then(Value::as_array);
    let mut out = Vec::new();
    for f in files.into_iter().flatten().take(MAX_ROOT_FILES) {
        let (Some(src), Some(dst)) = (
            f.get("src").and_then(Value::as_str),
            f.get("dst").and_then(Value::as_str),
        ) else {
            continue;
        };
        let src = if let Some(rest) = src.strip_prefix("~/") {
            std::env::var_os("HOME")
                .map(|h| Path::new(&h).join(rest))
                .unwrap_or_else(|| PathBuf::from(src))
        } else {
            mdir.join(src)
        };
        if src.is_file() {
            out.push((src, dst.to_string()));
        }
    }
    out
}

/// Every program of the manifest that gathers entropy from the clock: the `root.files` that are
/// programs, and the programs of each image service's command, read from its image's layers
/// ([`crate::oci::Image::scan_command`]). Errors of reading are no finding.
pub fn find_programs(oci: &[OciService], m: &Value, manifest_path: &str) -> Vec<Found> {
    let fips = manifest_fips(m);
    let mut out = Vec::new();
    for (src, dst) in root_files(m, manifest_path) {
        if let Some(what) = scan_file(&src, fips) {
            out.push(Found {
                owner: "root.files".into(),
                program: dst,
                what,
            });
        }
    }
    let mut done: Vec<&str> = Vec::new();
    for o in oci {
        // the versions of a service (Milestone 392) and services of one image read it once
        if done.contains(&o.svc.as_str()) || o.version.is_some() {
            continue;
        }
        done.push(&o.svc);
        let path = o
            .env
            .iter()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.as_str())
            .unwrap_or("/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
        let env_fips = fips || o.env.iter().any(|(k, v)| k == "GODEBUG" && godebug_fips(v));
        let words = command_words(&o.final_cmd);
        if let Ok(Some((program, what))) = o.img.scan_command(&words, path, env_fips) {
            out.push(Found {
                owner: format!("services: {}", o.service),
                program,
                what,
            });
        }
    }
    out
}

/// [`find_programs`] for the manifest at `path` as `hydo build` reads it for `arch`: Err (the
/// reason) when the manifest or one of its images cannot be read, for example before
/// fetch-images.sh fetched them. Prints nothing.
pub fn find_in_manifest(ctx: &crate::Ctx, path: &str, arch: &str) -> Result<Vec<Found>, String> {
    let mut o = std::io::sink();
    let mut e = std::io::sink();
    let mut io = crate::Io {
        out: &mut o,
        err: &mut e,
    };
    let p = crate::prepare(ctx, path, arch, &[], &mut io).map_err(|f| f.message())?;
    Ok(find_programs(&p.oci, &p.data, path))
}

/// Whether the manifest has `guest.clock_jitter: true`.
pub fn keyed(m: &Value) -> bool {
    m.get("guest")
        .and_then(|g| g.get("clock_jitter"))
        .and_then(Value::as_bool)
        == Some(true)
}

impl Found {
    /// `services: signer: /rustlsrng carries AWS-LC's CPU jitter entropy source`: one finding
    /// in a few words, without `; ` or `. `, so that [`first_of_warning`] can cut it out.
    pub fn brief(&self) -> String {
        format!(
            "{}: {} carries {}",
            self.owner,
            self.program,
            self.what.short()
        )
    }
}

/// What the warning says of each kind it names.
fn why(c: Carries) -> &'static str {
    match c {
        Carries::Jitter => {
            "recent AWS-LC (rustls' default provider aws-lc-rs among others) seeds its random \
             generator from its CPU jitter source at the first draw of randomness, also outside \
             FIPS mode, and aborts without a message (status 134) when the source's start-up \
             tests fail"
        }
        Carries::GoFips => {
            "Go's FIPS mode from Go 1.26 panics with \"failed to obtain initial entropy\" when \
             its entropy source's tests fail"
        }
        Carries::AwsLc => {
            "a program with AWS-LC whose symbols are stripped may carry the same CPU jitter \
             source"
        }
    }
}

/// The one `hydo build --check` warning for `found` in a manifest without `guest.clock_jitter:
/// true`; none when the manifest has the key or nothing was found. Its first words name the
/// strongest finding ([`Found::brief`]), and it ends with [`MARK`].
pub fn warnings(found: &[Found], m: &Value) -> Vec<String> {
    if found.is_empty() || keyed(m) {
        return Vec::new();
    }
    let mut found = found.to_vec();
    found.sort_by_key(|f| f.what.rank());
    let list: Vec<String> = found.iter().map(Found::brief).collect();
    let mut kinds: Vec<Carries> = found.iter().map(|f| f.what).collect();
    kinds.dedup();
    let whys: Vec<&str> = kinds.into_iter().map(why).collect();
    vec![format!(
        "{MARK}{}. Each read of the guest's clock moves it \
         by the same step, so their start-up tests of the clock fail: {}. Set guest.clock_jitter: true in hydo.yaml \
         (`hydo guide hazards`, \"Programs that gather entropy from the clock\"); the key \
         changes the clock of every run, so the runs' fingerprints change",
        list.join("; "),
        whys.join("; ")
    )]
}

/// The first finding of a warning of [`warnings`] in a line of `hydo build --check`'s output,
/// for the comment beside the key that `hydo onboard --auto` sets.
pub fn first_of_warning(line: &str) -> Option<String> {
    let rest = &line[line.find(MARK)? + MARK.len()..];
    let end = [rest.find("; "), rest.find(". ")]
        .into_iter()
        .flatten()
        .min()?;
    Some(rest[..end].to_string())
}

/// The comment that `hydo onboard --auto` and `hydo compose` write beside the key they set, from
/// a finding's [`Found::brief`].
pub fn comment(brief: &str) -> String {
    format!(
        "{brief}, which stops at its start when every read of the clock moves it by the same \
         step (hydo build --check)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elf(body: &[u8]) -> Vec<u8> {
        let mut b = b"\x7fELF\x02\x01\x01".to_vec();
        b.extend_from_slice(&[0u8; 64]);
        b.extend_from_slice(body);
        b
    }

    /// Go's build information as Go 1.18 and later write it: the magic, the pointer size, the
    /// flags (2: inline strings), then at 32 the version and the module information.
    fn go_buildinfo(version: &str, settings: &str) -> Vec<u8> {
        let mut b = GO_BUILDINF.to_vec();
        b.push(8);
        b.push(2);
        b.resize(32, 0);
        b.push(version.len() as u8);
        b.extend_from_slice(version.as_bytes());
        let mi = format!("path\tx\nmod\tx\t(devel)\t\n{settings}");
        b.push(mi.len() as u8);
        b.extend_from_slice(mi.as_bytes());
        b
    }

    #[test]
    fn the_markers_of_aws_lc_and_its_jitter_source() {
        assert_eq!(
            carries(&elf(b"..aws_lc_0_48_0_jent_entropy_init_ex..")),
            Some(Carries::Jitter)
        );
        assert_eq!(
            carries(&elf(b"/cargo/registry/aws-lc-rs-1.20.0/src/ec.rs")),
            Some(Carries::AwsLc)
        );
        assert_eq!(carries(&elf(b"openssl RAND_bytes")), None);
        // a script that names the function is no program
        assert_eq!(carries(b"#!/bin/sh\necho jent_entropy_init\n"), None);
    }

    #[test]
    fn go_in_fips_mode_from_its_build_information_or_its_environment() {
        let fips = go_buildinfo(
            "go1.27.3",
            "build\tDefaultGODEBUG=fips140=on,tracebacklabels=0\nbuild\tGOFIPS140=latest\n",
        );
        assert_eq!(carries(&elf(&fips)), Some(Carries::GoFips));
        let only_debug = go_buildinfo("go1.26.0", "build\tDefaultGODEBUG=fips140=only\n");
        assert_eq!(carries(&elf(&only_debug)), Some(Carries::GoFips));
        let plain = go_buildinfo("go1.27.3", "build\tDefaultGODEBUG=tracebacklabels=0\n");
        assert_eq!(carries(&elf(&plain)), None);
        // GODEBUG=fips140=on where the program runs
        let mut c = std::io::Cursor::new(elf(&plain));
        assert_eq!(scan_reader(&mut c, true).unwrap(), Some(Carries::GoFips));
        // Go 1.25 had no such source, and the frozen module v1.0.0 seeds from the kernel
        let old = go_buildinfo("go1.25.4", "build\tGOFIPS140=latest\n");
        assert_eq!(carries(&elf(&old)), None);
        let frozen = go_buildinfo("go1.27.3", "build\tGOFIPS140=v1.0.0\n");
        assert_eq!(carries(&elf(&frozen)), None);
        assert!(godebug_fips("x509sha1=1,fips140=on") && !godebug_fips("fips140=off"));
    }

    #[test]
    fn a_marker_across_two_blocks_is_found() {
        // the marker starts 8 bytes before the end of the first block of 1 MiB
        let mut b = elf(b"");
        b.resize((1 << 20) - 4, b'x');
        b.extend_from_slice(b"jent_entropy_init");
        b.extend_from_slice(&[b'y'; 4096]);
        assert_eq!(carries(&b), Some(Carries::Jitter));
        let mut g = elf(b"");
        g.resize((1 << 20) - 20, b'x');
        g.extend_from_slice(&go_buildinfo("go1.27.1", "build\tGOFIPS140=latest\n"));
        assert_eq!(carries(&g), Some(Carries::GoFips));
    }

    #[test]
    fn the_warning_names_each_program_and_the_key() {
        let found = vec![
            Found {
                owner: "root.files".into(),
                program: "/bin/fipsgo".into(),
                what: Carries::GoFips,
            },
            Found {
                owner: "services: signer".into(),
                program: "/rustlsrng".into(),
                what: Carries::Jitter,
            },
        ];
        let m = serde_json::json!({"name": "x"});
        let w = warnings(&found, &m);
        assert_eq!(w.len(), 1);
        assert!(
            w[0].contains("Set guest.clock_jitter: true in hydo.yaml"),
            "{}",
            w[0]
        );
        // the jitter source first
        assert!(
            w[0].starts_with("programs that gather entropy from the clock: services: signer: /rustlsrng carries AWS-LC's CPU jitter entropy source; root.files: /bin/fipsgo carries the entropy source of Go's FIPS mode. "),
            "{}",
            w[0]
        );
        let keyed = serde_json::json!({"guest": {"clock_jitter": true}});
        assert!(warnings(&found, &keyed).is_empty());
        assert!(warnings(&[], &m).is_empty());
        let line = format!("hydo-build: warning: {}", w[0]);
        let first = first_of_warning(&line).unwrap();
        assert_eq!(
            first,
            "services: signer: /rustlsrng carries AWS-LC's CPU jitter entropy source"
        );
        assert_eq!(
            comment(&first),
            "services: signer: /rustlsrng carries AWS-LC's CPU jitter entropy source, which stops \
             at its start when every read of the clock moves it by the same step (hydo build \
             --check)"
        );
        // one finding alone ends at the sentence's end
        let one = warnings(&found[..1], &m);
        assert_eq!(
            first_of_warning(&one[0]).unwrap(),
            "root.files: /bin/fipsgo carries the entropy source of Go's FIPS mode"
        );
    }

    #[test]
    fn command_words_leave_out_options_and_assignments() {
        assert_eq!(
            command_words("'/usr/local/bin/api' '--port' 'X=1' serve"),
            vec!["/usr/local/bin/api", "serve"]
        );
    }
}
