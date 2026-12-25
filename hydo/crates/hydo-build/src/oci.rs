//! Services whose files come from a Docker/OCI image (`services[].image`): port of
//! hydo/onboard/hydo_oci.py. No network access: the image is a file on disk, an OCI image layout
//! directory or a tar archive (`docker save`, skopeo's docker-archive:/oci-archive:, optionally
//! gzip-compressed). Each image service gets its own root `/oci/<service>` in the guest and runs
//! chrooted there; the layers are applied in order with whiteouts; owners and modes come from the
//! layer tars and go into the ext4 root with debugfs (x86_64) or into the cpio headers (arm64);
//! every blob is checked against its digest and every layer against the config's diff_ids.
//! The launchers, `hydo-oci` and image.json are written byte for byte as hydo_oci.py wrote them.

use crate::cpio::{Meta, S_IFDIR, S_IFIFO, S_IFLNK, S_IFREG};
use crate::fsx::{self, io_fail, is_link, lexists};
use crate::shell::shq;
use crate::tarball::{self, Member};
use crate::{errln, outln, pyjson, Fail, Io};
use hydo_manifest::py;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const OCI_KEYS: &[&str] = &[
    "image",
    "image_ref",
    "entrypoint",
    "workdir",
    "user",
    "env",
    "env_file",
    "mounts",
    "writable",
    "drop",
    "own_parent",
    "pid_namespace",
];
const DEFAULT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
const BINDS: &[&str] = &["proc", "sys", "dev", "tmp", "data"];
/// Where an image service of the fingerprint epoch 5 sees the guest's own `/tmp`, which every
/// service shares (Milestone 331): a mount point in its tree, beside hydo's busybox.
const GUEST_TMP: &str = ".hydo/tmp";

/// The guest's folder that is an image service's own `/tmp` from the fingerprint epoch 5
/// (Milestone 331): a file the service writes to its `/tmp/x` is `/tmp/oci/<service>/x` for the
/// workload, the checks and the service's `logs:`.
pub fn own_tmp_dir(svc: &str) -> String {
    format!("/tmp/oci/{svc}")
}
const PASS_ENV: &[&str] = &[
    "HYDO_FROM",
    "HYDO_TO",
    "HYDO_STEPS",
    "HYDO_ACKED",
    "HYDO_OUTCOMES",
    "HYDO_FAILED",
    "HYDO_LOG",
    "HYDO_SVC",
    "HYDO_VALUE",
];
const HOSTS: &str = "127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n";
const INDEX_TYPES: &[&str] = &[
    "application/vnd.oci.image.index.v1+json",
    "application/vnd.docker.distribution.manifest.list.v2+json",
];

/// An OciError: its text becomes the manifest refusal.
type R<T> = Result<T, String>;

fn arch_name(arch: &str) -> &'static str {
    if arch == "arm64" {
        "arm64"
    } else {
        "amd64"
    }
}

fn sha_hex(b: &[u8]) -> String {
    crate::sha::Sha::hex_of(b)
}

// ------------------------------------------------------------------ reading an image file
enum Source {
    Dir(PathBuf),
    Tar {
        file: PathBuf,
        _tmp: Option<TempFile>,
        members: HashMap<String, Member>,
        all: Vec<Member>,
    },
}

/// A decompressed archive, removed when dropped.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn open_tar(path: &Path) -> R<(PathBuf, Option<TempFile>, Vec<Member>)> {
    let mut f = File::open(path).map_err(|e| e.to_string())?;
    let mut head = [0u8; 6];
    let n = f.read(&mut head).map_err(|e| e.to_string())?;
    let (file, tmp) = if n >= 2 && head[..2] == [0x1f, 0x8b] {
        let t = std::env::temp_dir().join(format!(
            "hydo-oci-archive-{}-{}.tar",
            std::process::id(),
            crate::unique()
        ));
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut d = flate2::read::MultiGzDecoder::new(std::io::BufReader::new(f));
        let mut o = File::create(&t).map_err(|e| e.to_string())?;
        let tf = TempFile(t.clone());
        std::io::copy(&mut d, &mut o).map_err(|e| format!("gzip: {e}"))?;
        (t, Some(tf))
    } else if n >= 3 && &head[..3] == b"BZh" {
        return Err(
            "bzip2-compressed archives are not read; use a plain or gzip-compressed tar".into(),
        );
    } else if n >= 6 && head == [0xfd, b'7', b'z', b'X', b'Z', 0] {
        return Err(
            "xz-compressed archives are not read; use a plain or gzip-compressed tar".into(),
        );
    } else {
        (path.to_path_buf(), None)
    };
    let mut fh = File::open(&file).map_err(|e| e.to_string())?;
    let mems = tarball::members(&mut fh)?;
    Ok((file, tmp, mems))
}

impl Source {
    fn new(path: &str) -> R<Source> {
        let p = Path::new(path);
        if p.is_dir() {
            return Ok(Source::Dir(p.to_path_buf()));
        }
        let (file, tmp, all) = open_tar(p).map_err(|e| {
            format!("{path}: not an OCI layout directory or a readable tar archive ({e})")
        })?;
        let mut members = HashMap::new();
        for m in &all {
            members.insert(py::normpath(m.name.trim_start_matches('/')), m.clone());
        }
        Ok(Source::Tar {
            file,
            _tmp: tmp,
            members,
            all,
        })
    }

    fn is_tar(&self) -> bool {
        matches!(self, Source::Tar { .. })
    }

    fn member(&self, name: &str) -> Option<Member> {
        let Source::Tar { members, .. } = self else {
            return None;
        };
        let mut name = py::normpath(name.trim_start_matches('/'));
        for _ in 0..16 {
            let mi = members.get(&name)?;
            if mi.issym() {
                name = py::normpath(&join_rel(&py::dirname(&name), &mi.linkname));
                continue;
            }
            return Some(mi.clone());
        }
        None
    }

    fn exists(&self, name: &str) -> bool {
        match self {
            Source::Dir(d) => d.join(name).is_file(),
            Source::Tar { .. } => self.member(name).is_some(),
        }
    }

    /// The bytes of a member (a hard link reads its target's).
    fn open(&self, src_path: &str, name: &str) -> R<Box<dyn Read>> {
        match self {
            Source::Dir(d) => {
                let p = d.join(name);
                if !p.is_file() {
                    return Err(format!("{src_path}: {name} missing"));
                }
                Ok(Box::new(File::open(&p).map_err(|e| e.to_string())?))
            }
            Source::Tar { file, all, .. } => {
                let mut mi = self
                    .member(name)
                    .ok_or_else(|| format!("{src_path}: {name} missing from the archive"))?;
                if mi.islnk() {
                    let target = py::normpath(&mi.linkname);
                    mi = all
                        .iter()
                        .rev()
                        .find(|m| py::normpath(&m.name) == target && !m.islnk())
                        .cloned()
                        .ok_or_else(|| format!("{src_path}: {name}: link target missing"))?;
                }
                if !mi.has_data() {
                    return Err(format!("{src_path}: {name} is not a file in the archive"));
                }
                let mut f = File::open(file).map_err(|e| e.to_string())?;
                f.seek(SeekFrom::Start(mi.offset_data))
                    .map_err(|e| e.to_string())?;
                Ok(Box::new(f.take(mi.size)))
            }
        }
    }

    /// The size of a member, its first 4 bytes and its last 4 (a hard link reads its
    /// target's), without reading the rest: what [`Image::unpacked_bytes`] needs of a layer.
    fn ends(&self, src_path: &str, name: &str) -> R<(u64, Vec<u8>, Vec<u8>)> {
        let (path, start, size) = match self {
            Source::Dir(d) => {
                let p = d.join(name);
                let n = fs::metadata(&p)
                    .map_err(|_| format!("{src_path}: {name} missing"))?
                    .len();
                (p, 0, n)
            }
            Source::Tar { file, all, .. } => {
                let mut mi = self
                    .member(name)
                    .ok_or_else(|| format!("{src_path}: {name} missing from the archive"))?;
                if mi.islnk() {
                    let target = py::normpath(&mi.linkname);
                    mi = all
                        .iter()
                        .rev()
                        .find(|m| py::normpath(&m.name) == target && !m.islnk())
                        .cloned()
                        .ok_or_else(|| format!("{src_path}: {name}: link target missing"))?;
                }
                (file.clone(), mi.offset_data, mi.size)
            }
        };
        let mut f = File::open(&path).map_err(|e| e.to_string())?;
        let k = size.min(4) as usize;
        let mut head = vec![0u8; k];
        f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        f.read_exact(&mut head).map_err(|e| e.to_string())?;
        let mut tail = vec![0u8; k];
        f.seek(SeekFrom::Start(start + size - k as u64))
            .map_err(|e| e.to_string())?;
        f.read_exact(&mut tail).map_err(|e| e.to_string())?;
        Ok((size, head, tail))
    }

    fn read(&self, src_path: &str, name: &str, digest: Option<&str>) -> R<Vec<u8>> {
        let mut b = Vec::new();
        self.open(src_path, name)?
            .read_to_end(&mut b)
            .map_err(|e| e.to_string())?;
        if let Some(d) = digest {
            check_digest(&b, d, name)?;
        }
        Ok(b)
    }
}

fn join_rel(dir: &str, t: &str) -> String {
    if t.starts_with('/') || dir.is_empty() {
        t.to_string()
    } else {
        format!("{dir}/{t}")
    }
}

fn check_digest(b: &[u8], digest: &str, what: &str) -> R<()> {
    let (algo, hexd) = digest.split_once(':').unwrap_or((digest, ""));
    if algo != "sha256" {
        return Err(format!("{what}: digest {digest}: only sha256 is supported"));
    }
    let got = sha_hex(b);
    if got != hexd {
        return Err(format!(
            "{what}: content sha256:{got} does not match its digest {digest}"
        ));
    }
    Ok(())
}

fn blob(digest: &str) -> String {
    let (algo, hexd) = digest.split_once(':').unwrap_or((digest, ""));
    format!("blobs/{algo}/{hexd}")
}

fn norm_ref(r: &str) -> String {
    let r = r.strip_prefix("docker.io/").unwrap_or(r);
    r.strip_prefix("library/").unwrap_or(r).to_string()
}

/// `_ref_matches(ref, names)`.
fn ref_matches(r: &str, names: &[Option<String>]) -> bool {
    for n in names.iter().flatten() {
        if n.is_empty() {
            continue;
        }
        let tail = r.rsplit(':').next().unwrap_or(r);
        if n == r || norm_ref(n) == norm_ref(r) || (!n.contains(':') && tail == n) {
            return true;
        }
    }
    false
}

fn loads(b: &[u8], what: &str) -> R<Value> {
    serde_json::from_slice(b).map_err(|e| format!("{what}: not valid JSON ({e})"))
}

fn sget<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    v.as_object()
        .and_then(|o| o.get(k))
        .filter(|x| !x.is_null())
}

fn opt_str(v: Option<&Value>) -> Option<String> {
    match v {
        None | Some(Value::Null) => None,
        Some(x) => Some(py::str_of(x)),
    }
}

/// Milestone 450 (tentative number): the folder that keeps [`Image::tree_bytes_without`]'s
/// counts (`<build folder>/tree-bytes`), set once by the build; none: nothing is kept.
static TREE_CACHE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Keep [`Image::tree_bytes_without`]'s counts in `dir`.
pub fn keep_tree_bytes_in(dir: &Path) {
    let _ = TREE_CACHE.set(dir.to_path_buf());
}

/// The cache key of a tree's count: the layers' uncompressed digests in order, and the paths
/// left out. None when a layer has no digest.
fn tree_cache_key(diff_ids: &[Value], drop: &[String]) -> Option<String> {
    let mut h = Sha256::new();
    h.update(b"tree-bytes v1\n");
    for d in diff_ids {
        let d = d.as_str().filter(|d| d.starts_with("sha256:"))?;
        h.update(d.as_bytes());
        h.update(b"\n");
    }
    h.update(b"drop\n");
    for p in drop {
        h.update(p.as_bytes());
        h.update(b"\n");
    }
    Some(fsx::hex(&h.finalize()))
}

fn tree_cache_get(key: &str) -> Option<u64> {
    let d = TREE_CACHE.get()?;
    fs::read_to_string(d.join(key)).ok()?.trim().parse().ok()
}

fn tree_cache_put(key: &str, n: u64) {
    tree_cache_put_all(key, &[n]);
}

/// Every number of a kept file ([`Image::parts_bytes`] keeps several in one).
fn tree_cache_get_all(key: &str) -> Option<Vec<u64>> {
    let d = TREE_CACHE.get()?;
    fs::read_to_string(d.join(key))
        .ok()?
        .split_whitespace()
        .map(|w| w.parse().ok())
        .collect()
}

fn tree_cache_put_all(key: &str, v: &[u64]) {
    let Some(d) = TREE_CACHE.get() else { return };
    if fs::create_dir_all(d).is_err() {
        return;
    }
    let text: Vec<String> = v.iter().map(u64::to_string).collect();
    // written whole, then renamed: a reader never sees a part
    let tmp = d.join(format!("{key}.{}", std::process::id()));
    if fs::write(&tmp, format!("{}\n", text.join(" "))).is_ok() {
        let _ = fs::rename(&tmp, d.join(key));
    }
}

/// Milestone 489 (tentative number): the key of [`Image::scan_command`]'s answer: the layers'
/// uncompressed digests, the command's words, `PATH` and the FIPS environment. None when a
/// layer has no digest.
fn entropy_cache_key(
    diff_ids: &[Value],
    words: &[String],
    path: &str,
    fips: bool,
) -> Option<String> {
    let mut h = Sha256::new();
    h.update(b"clock-entropy v1\n");
    for d in diff_ids {
        let d = d.as_str().filter(|d| d.starts_with("sha256:"))?;
        h.update(d.as_bytes());
        h.update(b"\n");
    }
    h.update(b"words\n");
    for w in words {
        h.update(w.as_bytes());
        h.update(b"\n");
    }
    h.update(format!("path {path}\nfips {fips}\n").as_bytes());
    Some(fsx::hex(&h.finalize()))
}

/// The folder of [`Image::scan_command`]'s answers: `clock-entropy` beside `tree-bytes` in the
/// build folder.
fn entropy_cache_dir() -> Option<PathBuf> {
    Some(TREE_CACHE.get()?.parent()?.join("clock-entropy"))
}

fn entropy_cache_get(key: &str) -> Option<String> {
    let d = entropy_cache_dir()?;
    Some(fs::read_to_string(d.join(key)).ok()?.trim().to_string())
}

fn entropy_cache_put(key: &str, t: &str) {
    let Some(d) = entropy_cache_dir() else { return };
    if fs::create_dir_all(&d).is_err() {
        return;
    }
    let tmp = d.join(format!("{key}.{}", std::process::id()));
    if fs::write(&tmp, format!("{t}\n")).is_ok() {
        let _ = fs::rename(&tmp, d.join(key));
    }
}

/// A member's name as a path relative to the root: no `.`, `..` resolved, no leading `/`.
fn norm_rel(n: &str) -> String {
    let mut v: Vec<&str> = Vec::new();
    for c in n.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                v.pop();
            }
            c => v.push(c),
        }
    }
    v.join("/")
}

/// The path (relative) of the regular file or hard link that `abs` names in the tree `view`,
/// symbolic links followed (of the file and of its folders, at most 40).
fn resolve_in(
    view: &std::collections::BTreeMap<String, (usize, Member)>,
    abs: &str,
) -> Option<String> {
    let mut todo: Vec<String> = norm_rel(abs).split('/').rev().map(str::to_string).collect();
    let mut done: Vec<String> = Vec::new();
    let mut hops = 0;
    while let Some(c) = todo.pop() {
        if c.is_empty() {
            continue;
        }
        if c == ".." {
            done.pop();
            continue;
        }
        let here = if done.is_empty() {
            c.clone()
        } else {
            format!("{}/{c}", done.join("/"))
        };
        let (_, mi) = view.get(&here)?;
        if mi.issym() {
            hops += 1;
            if hops > 40 {
                return None;
            }
            if mi.linkname.starts_with('/') {
                done.clear();
            }
            for t in mi.linkname.split('/').rev() {
                if !t.is_empty() && t != "." {
                    todo.push(t.to_string());
                }
            }
            continue;
        }
        done.push(c);
    }
    let p = done.join("/");
    let (_, mi) = view.get(&p)?;
    (mi.isreg() || mi.islnk()).then_some(p)
}

/// A file of an image's tree that [`Image::read_files`] read: its path and its bytes.
pub type ImageFile = (String, Vec<u8>);

/// The selected image: config, layers, digests.
pub struct Image {
    pub path: String,
    src: Source,
    pub manifest_digest: Option<String>,
    pub config_digest: String,
    pub config: Value,
    /// (blob name, compressed digest or None for docker save archives)
    pub layers: Vec<(String, Option<String>)>,
    pub ref_names: Vec<String>,
    pub diff_ids: Vec<Value>,
    /// Milestone 489 (tentative number): the members of every layer, read once for
    /// [`Image::tree_bytes`] and [`Image::scan_command`] together.
    members: std::sync::OnceLock<Vec<Vec<Member>>>,
}

impl Image {
    pub fn new(path: &str, rf: Option<&str>, arch: &str) -> R<Image> {
        let src = Source::new(path)?;
        let mut img = Image {
            path: path.to_string(),
            src,
            manifest_digest: None,
            config_digest: String::new(),
            config: Value::Null,
            layers: Vec::new(),
            ref_names: Vec::new(),
            diff_ids: Vec::new(),
            members: std::sync::OnceLock::new(),
        };
        if img.src.is_tar() && img.src.exists("manifest.json") {
            img.docker(rf)?;
        } else if img.src.exists("index.json") {
            img.oci(rf, arch)?;
        } else {
            return Err(format!(
                "{path}: neither a docker save archive (manifest.json) nor an OCI layout (index.json)"
            ));
        }
        let cfg = &img.config;
        if !cfg.is_object() {
            return Err(format!("{path}: the image config is not a JSON object"));
        }
        let want = arch_name(arch);
        let got = cfg.get("architecture").cloned().unwrap_or(Value::Null);
        let os_ = cfg
            .get("os")
            .cloned()
            .unwrap_or(Value::String("linux".into()));
        if os_.as_str() != Some("linux") || got.as_str() != Some(want) {
            let os_shown = cfg.get("os").cloned().unwrap_or(Value::Null);
            return Err(format!(
                "{path}: the image is {}/{}, but this build is for {arch} ({want}); use an image of that architecture (e.g. skopeo copy --override-arch {want} ...)",
                py::str_of(&os_shown),
                py::str_of(&got)
            ));
        }
        img.diff_ids = match sget(cfg, "rootfs").and_then(|r| sget(r, "diff_ids")) {
            Some(Value::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        if img.diff_ids.len() != img.layers.len() {
            return Err(format!(
                "{path}: {} layers but {} rootfs.diff_ids in the config",
                img.layers.len(),
                img.diff_ids.len()
            ));
        }
        Ok(img)
    }

    fn docker(&mut self, rf: Option<&str>) -> R<()> {
        let p = self.path.clone();
        let entries = loads(&self.src.read(&p, "manifest.json", None)?, "manifest.json")?;
        let entries = match entries {
            Value::Array(a) if !a.is_empty() => a,
            _ => return Err(format!("{p}: manifest.json lists no images")),
        };
        let cfg_hex = |e: &Value| -> String {
            py::basename(&py::str_of(e.get("Config").unwrap_or(&Value::Null))).replace(".json", "")
        };
        let tags = |e: &Value| -> Vec<String> {
            match sget(e, "RepoTags") {
                Some(Value::Array(a)) if !a.is_empty() => a.iter().map(py::str_of).collect(),
                _ => Vec::new(),
            }
        };
        let pick: Vec<&Value> = match rf {
            Some(r) if r.starts_with("sha256:") => {
                entries.iter().filter(|e| cfg_hex(e) == r[7..]).collect()
            }
            Some(r) if !r.is_empty() => entries
                .iter()
                .filter(|e| ref_matches(r, &tags(e).into_iter().map(Some).collect::<Vec<_>>()))
                .collect(),
            _ => entries.iter().collect(),
        };
        if pick.len() != 1 {
            let what = if pick.is_empty() {
                format!(
                    "no image matches image_ref {}",
                    py::repr_str(rf.unwrap_or(""))
                )
            } else {
                "more than one image".to_string()
            };
            let has: Vec<String> = entries
                .iter()
                .map(|e| {
                    let t = tags(e);
                    if t.is_empty() {
                        "<untagged>".to_string()
                    } else {
                        t.join(",")
                    }
                })
                .collect();
            return Err(format!(
                "{p}: {what}; the archive has: {} (set image_ref: to a tag or the image id)",
                has.join(", ")
            ));
        }
        let e = pick[0];
        let cname = e
            .get("Config")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{p}: manifest.json: an entry without Config"))?
            .to_string();
        let hexd = cfg_hex(e);
        let cdig = if hexd.len() == 64
            && hexd
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            Some(format!("sha256:{hexd}"))
        } else {
            None
        };
        let cb = self.src.read(&p, &cname, cdig.as_deref())?;
        self.config_digest = cdig.unwrap_or_else(|| format!("sha256:{}", sha_hex(&cb)));
        self.config = loads(&cb, &cname)?;
        self.layers = match e.get("Layers") {
            Some(Value::Array(a)) => a.iter().map(|x| (py::str_of(x), None)).collect(),
            _ => return Err(format!("{p}: manifest.json: an entry without Layers")),
        };
        self.ref_names = tags(e);
        Ok(())
    }

    fn oci(&mut self, rf: Option<&str>, arch: &str) -> R<()> {
        let p = self.path.clone();
        let idx = loads(&self.src.read(&p, "index.json", None)?, "index.json")?;
        let descs: Vec<Value> = match sget(&idx, "manifests") {
            Some(Value::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        let ann = |d: &Value, k: &str| -> Option<String> {
            sget(d, "annotations").and_then(|a| opt_str(sget(a, k)))
        };
        let pick: Vec<&Value> = match rf {
            Some(r) if r.starts_with("sha256:") => descs
                .iter()
                .filter(|d| d.get("digest").and_then(Value::as_str) == Some(r))
                .collect(),
            Some(r) if !r.is_empty() => descs
                .iter()
                .filter(|d| {
                    ref_matches(
                        r,
                        &[
                            ann(d, "org.opencontainers.image.ref.name"),
                            ann(d, "io.containerd.image.name"),
                        ],
                    )
                })
                .collect(),
            _ => descs.iter().collect(),
        };
        if pick.len() != 1 {
            let names: Vec<String> = descs
                .iter()
                .map(|d| {
                    ann(d, "org.opencontainers.image.ref.name")
                        .filter(|x| !x.is_empty())
                        .unwrap_or_else(|| py::str_of(d.get("digest").unwrap_or(&Value::Null)))
                })
                .collect();
            let what = if pick.is_empty() {
                format!(
                    "no manifest matches image_ref {}",
                    py::repr_str(rf.unwrap_or(""))
                )
            } else {
                "more than one image".to_string()
            };
            return Err(format!(
                "{p}: {what}; index.json has: {} (set image_ref: to a tag or a digest)",
                names.join(", ")
            ));
        }
        let mut d = pick[0].clone();
        self.ref_names = ann(&d, "org.opencontainers.image.ref.name")
            .filter(|x| !x.is_empty())
            .into_iter()
            .collect();
        for _ in 0..4 {
            let dig = d
                .get("digest")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{p}: a descriptor without a digest"))?
                .to_string();
            let body = self.src.read(&p, &blob(&dig), Some(&dig))?;
            let doc = loads(&body, &blob(&dig))?;
            let mt = opt_str(sget(&d, "mediaType").filter(|x| py::truthy(x)))
                .or_else(|| opt_str(sget(&doc, "mediaType")));
            let is_index = mt.as_deref().is_some_and(|m| INDEX_TYPES.contains(&m))
                || doc.as_object().is_some_and(|o| o.contains_key("manifests"));
            if is_index {
                let want = arch_name(arch);
                let ms: Vec<Value> = match sget(&doc, "manifests") {
                    Some(Value::Array(a)) => a.clone(),
                    _ => Vec::new(),
                };
                let plat = |x: &Value, k: &str| -> Value {
                    sget(x, "platform")
                        .and_then(|pl| pl.get(k).cloned())
                        .unwrap_or(Value::Null)
                };
                let cand: Vec<&Value> = ms
                    .iter()
                    .filter(|x| {
                        plat(x, "os").as_str() == Some("linux")
                            && plat(x, "architecture").as_str() == Some(want)
                    })
                    .collect();
                if cand.is_empty() {
                    let mut plats: Vec<String> = ms
                        .iter()
                        .map(|x| {
                            format!(
                                "{}/{}",
                                py::str_of(&plat(x, "os")),
                                py::str_of(&plat(x, "architecture"))
                            )
                        })
                        .collect();
                    plats.sort();
                    plats.dedup();
                    return Err(format!(
                        "{p}: the image index has no linux/{want} manifest (has {})",
                        plats.join(", ")
                    ));
                }
                d = cand[0].clone();
                continue;
            }
            self.manifest_digest = Some(dig);
            let c = doc
                .get("config")
                .ok_or_else(|| format!("{p}: a manifest without a config"))?;
            let cdig = c
                .get("digest")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("{p}: a config without a digest"))?
                .to_string();
            let cb = self.src.read(&p, &blob(&cdig), Some(&cdig))?;
            self.config_digest = cdig;
            self.config = loads(&cb, "config")?;
            self.layers = match sget(&doc, "layers") {
                Some(Value::Array(a)) => a
                    .iter()
                    .map(|l| {
                        let dg = py::str_of(l.get("digest").unwrap_or(&Value::Null));
                        (blob(&dg), Some(dg))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            return Ok(());
        }
        Err(format!("{p}: image index nested too deeply"))
    }

    /// About how many bytes the image's layers hold unpacked, read without unpacking them: a
    /// plain layer's size, and a gzip layer's own record of its size (the last 4 bytes of a gzip
    /// stream, modulo 4 GiB; Milestone 324). A zstd layer is decoded and counted (Milestone 413;
    /// before, it counted its compressed size). A file
    /// that a later layer replaces or deletes counts in each layer, so the estimate errs high.
    pub fn unpacked_bytes(&self) -> R<u64> {
        let mut total = 0u64;
        for (name, _) in &self.layers {
            let (size, head, tail) = self.src.ends(&self.path, name)?;
            let n = if head == ZSTD_MAGIC {
                // Milestone 413: a zstd frame seldom records its size, so the layer is decoded
                let r = self.src.open(&self.path, name)?;
                let mut z = Zstd::new(std::io::BufReader::with_capacity(1 << 20, r));
                std::io::copy(&mut z, &mut std::io::sink())
                    .map_err(|e| format!("{}: layer {name}: {e}", self.path))?
            } else if head.len() >= 2 && head[..2] == [0x1f, 0x8b] && tail.len() == 4 {
                let mut n = u32::from_le_bytes([tail[0], tail[1], tail[2], tail[3]]) as u64;
                // a layer of more than 4 GiB unpacked: its record wrapped around. A layer that
                // gzip cannot shrink is a little larger stored than unpacked (deflate's stored
                // blocks and gzip's header), so only a record well below the stored size wrapped
                // (merge batch 10: macOS tar's layer of 40 MiB of noise was 10,595 bytes larger
                // stored, and counted 4 GiB more)
                let floor = size.saturating_sub(size / 1024 + 1024);
                while n < floor {
                    n += 1 << 32;
                }
                n
            } else {
                size
            };
            total += n;
        }
        Ok(total)
    }

    /// The bytes of the image's layers as they are stored, compressed (Milestone 338): about
    /// what the image adds to a compressed initramfs, which is gzip at level 9 too.
    pub fn stored_bytes(&self) -> R<u64> {
        let mut total = 0u64;
        for (name, _) in &self.layers {
            total += self.src.ends(&self.path, name)?.0;
        }
        Ok(total)
    }

    /// Milestone 407: the bytes that the image's tree takes on the build machine's disk once
    /// unpacked, as `du` counts them, read from the layers' members without unpacking them: the
    /// layers applied in order with their whiteouts, each directory one block of 4 KiB, each
    /// regular file its size in whole blocks, a hard link and a short symbolic link nothing, and a
    /// symbolic link of 60 bytes or more one block. The RocketMQ image's tree took 382.1 MiB, and
    /// this reads 380.6 MiB; the layers' own sizes ([`Image::unpacked_bytes`]) say 370.7 MiB.
    pub fn tree_bytes(&self) -> R<u64> {
        self.tree_bytes_without(&[])
    }

    /// [`Image::tree_bytes`] without the paths `drop` (relative to the root, Milestone 434's
    /// `drop:`), as the build leaves them out after the last layer.
    pub fn tree_bytes_without(&self, drop: &[String]) -> R<u64> {
        // Milestone 450 (tentative number): the count of the same layers (by their diff_ids) and
        // the same `drop:` is kept in the build folder, so `hydo build --check` and the build
        // after it, or a build again, do not read every layer for it
        let key = tree_cache_key(&self.diff_ids, drop);
        if let Some(n) = key.as_deref().and_then(tree_cache_get) {
            return Ok(n);
        }
        // the root directory itself
        let n = (self.tree_blocks(drop)?.values().sum::<u64>() + 1) * 4096;
        if let Some(k) = key.as_deref() {
            tree_cache_put(k, n);
        }
        Ok(n)
    }

    /// Milestone 445 (tentative number): the largest folders of the tree three levels deep (a
    /// shallower path when it has nothing deeper), without the paths `drop`, as (`/path`, MiB),
    /// the largest first, at most `n` of at least 32 MiB: what a `drop:` list may leave out of an
    /// image that does not fit a disk.
    pub fn largest_folders(&self, drop: &[String], n: usize) -> R<Vec<(String, u64)>> {
        let mut by: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
        for (p, b) in self.tree_blocks(drop)? {
            // a file counts in its folder, down to three levels; a file at the top as itself
            let parts: Vec<&str> = p.split('/').collect();
            let k = match parts.len() {
                1 => p.clone(),
                2 | 3 => parts[..parts.len() - 1].join("/"),
                _ => parts[..3].join("/"),
            };
            *by.entry(format!("/{k}")).or_default() += b;
        }
        let mut v: Vec<(String, u64)> = by
            .into_iter()
            .map(|(p, b)| (p, (b * 4096) >> 20))
            .filter(|(_, m)| *m >= 32)
            .collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(n);
        Ok(v)
    }

    /// Milestone 485: the bytes, in whole blocks of 4 KiB, that each of `parts` (absolute paths)
    /// and everything under it take in the tree without the paths `drop`, and the whole tree's
    /// bytes ([`Image::tree_bytes_without`]). One reading of the layers gives both, and the
    /// counts are kept in one file beside that function's, by the same layers, `drop:` and
    /// parts.
    pub fn parts_bytes(&self, drop: &[String], parts: &[&str]) -> R<(Vec<u64>, u64)> {
        // one kept file for every part: the parts' counts and the tree's, in this order
        let mut d = drop.to_vec();
        d.push("parts".into());
        d.extend(parts.iter().map(|p| p.to_string()));
        let key = tree_cache_key(&self.diff_ids, &d);
        if let Some(v) = key.as_deref().and_then(tree_cache_get_all) {
            if v.len() == parts.len() + 1 {
                return Ok((v[..parts.len()].to_vec(), v[parts.len()]));
            }
        }
        let tree = self.tree_blocks(drop)?;
        let total = (tree.values().sum::<u64>() + 1) * 4096;
        let mut out = Vec::new();
        for p in parts {
            let rel = p.trim_matches('/');
            let pre = format!("{rel}/");
            let blocks: u64 = tree.get(rel).copied().unwrap_or(0)
                + tree
                    .range(pre.clone()..)
                    .take_while(|(k, _)| k.starts_with(&pre))
                    .map(|(_, b)| *b)
                    .sum::<u64>();
            out.push(blocks * 4096);
        }
        if let Some(k) = key.as_deref() {
            let mut all = out.clone();
            all.push(total);
            tree_cache_put_all(k, &all);
        }
        Ok((out, total))
    }

    /// The tree's paths (relative, without a leading `/`) and their blocks of 4 KiB, without the
    /// paths `drop`.
    fn tree_blocks(&self, drop: &[String]) -> R<std::collections::BTreeMap<String, u64>> {
        // path -> blocks of 4 KiB
        let mut tree: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
        let norm = |n: &str| -> String {
            let mut v: Vec<&str> = Vec::new();
            for c in n.split('/') {
                match c {
                    "" | "." => {}
                    ".." => {
                        v.pop();
                    }
                    c => v.push(c),
                }
            }
            v.join("/")
        };
        let under = |tree: &mut std::collections::BTreeMap<String, u64>, p: &str, me: bool| {
            let pre = format!("{p}/");
            let gone: Vec<String> = tree
                .range(pre.clone()..)
                .take_while(|(k, _)| k.starts_with(&pre))
                .map(|(k, _)| k.clone())
                .collect();
            for k in gone {
                tree.remove(&k);
            }
            if me {
                tree.remove(p);
            }
        };
        // Milestone 456 (tentative number): the layers' members are read in parallel threads
        // (each layer decompressed once), then applied in order as before
        let all = self.all_members()?;
        for mems in all {
            for mi in mems {
                let n = norm(&mi.name);
                let (dir, base) = match n.rsplit_once('/') {
                    Some((d, b)) => (d.to_string(), b),
                    None => (String::new(), n.as_str()),
                };
                if base == ".wh..wh..opq" {
                    under(&mut tree, &dir, false);
                } else if let Some(t) = base.strip_prefix(".wh.") {
                    let p = if dir.is_empty() {
                        t.to_string()
                    } else {
                        format!("{dir}/{t}")
                    };
                    under(&mut tree, &p, true);
                }
            }
            for mi in mems {
                let n = norm(&mi.name);
                if n.is_empty() || n.rsplit('/').next().unwrap_or("").starts_with(".wh.") {
                    continue;
                }
                let blocks = if mi.isdir() {
                    1
                } else if mi.isreg() {
                    mi.size.div_ceil(4096)
                } else if mi.issym() {
                    u64::from(mi.linkname.len() >= 60)
                } else {
                    0
                };
                if !mi.isdir() {
                    // a file over a directory of an earlier layer replaces it and its content
                    under(&mut tree, &n, false);
                }
                tree.insert(n, blocks);
            }
        }
        for p in drop {
            let p = norm(p);
            if !p.is_empty() {
                under(&mut tree, &p, true);
            }
        }
        Ok(tree)
    }

    /// The members of every layer in order, read once in parallel threads and kept.
    fn all_members(&self) -> R<&Vec<Vec<Member>>> {
        if let Some(m) = self.members.get() {
            return Ok(m);
        }
        let names: Vec<&str> = self.layers.iter().map(|(n, _)| n.as_str()).collect();
        let all = parallel_in_order(&names, |name| self.layer_members(name))?;
        Ok(self.members.get_or_init(|| all))
    }

    /// Milestone 489 (tentative number): the program files that the command `words` names, read
    /// from the layers without unpacking them, for programs that gather entropy from the clock
    /// ([`crate::entropy`]). A bare name is looked up in `path` (the image's `PATH`); symbolic
    /// links are followed inside the image. Returns the first program with the strongest
    /// finding, as (its path in the image, what it carries). Each program is read up to
    /// [`crate::entropy::MAX_SCAN`] bytes from its layer, decompressed up to its member. The
    /// answer for the same layers, words, `PATH` and `env_fips` is kept beside
    /// [`Image::tree_bytes`]'s counts (`clock-entropy/` of the build folder), so the build after
    /// `--check` reads nothing again.
    pub fn scan_command(
        &self,
        words: &[String],
        path: &str,
        env_fips: bool,
    ) -> R<Option<(String, crate::entropy::Carries)>> {
        use crate::entropy::Carries;
        let key = entropy_cache_key(&self.diff_ids, words, path, env_fips);
        if let Some(t) = key.as_deref().and_then(entropy_cache_get) {
            let mut it = t.splitn(2, ' ');
            let what = match it.next() {
                Some("jitter") => Some(Carries::Jitter),
                Some("gofips") => Some(Carries::GoFips),
                Some("awslc") => Some(Carries::AwsLc),
                _ => None,
            };
            return Ok(what.zip(it.next()).map(|(w, p)| (p.to_string(), w)));
        }
        let view = self.final_view()?;
        let mut files: Vec<String> = Vec::new();
        for w in words {
            let cands: Vec<String> = if w.starts_with('/') {
                vec![w.clone()]
            } else if w.contains('/') {
                continue;
            } else {
                path.split(':')
                    .filter(|d| d.starts_with('/'))
                    .map(|d| format!("{}/{w}", d.trim_end_matches('/')))
                    .collect()
            };
            if let Some(f) = cands.iter().find_map(|c| resolve_in(&view, c)) {
                if !files.contains(&f) {
                    files.push(f);
                }
            }
        }
        let mut best: Option<(String, Carries)> = None;
        for f in &files {
            let Some((li, mi)) = view.get(f.as_str()) else {
                continue;
            };
            let what = self.scan_member(*li, mi, env_fips)?;
            if let Some(w) = what {
                let better = best.as_ref().is_none_or(|(_, b)| w.rank() < b.rank());
                if better {
                    best = Some((format!("/{f}"), w));
                }
                if w == Carries::Jitter {
                    break;
                }
            }
        }
        if let Some(k) = key.as_deref() {
            let t = match &best {
                Some((p, Carries::Jitter)) => format!("jitter {p}"),
                Some((p, Carries::GoFips)) => format!("gofips {p}"),
                Some((p, Carries::AwsLc)) => format!("awslc {p}"),
                None => "none".into(),
            };
            entropy_cache_put(k, &t);
        }
        Ok(best)
    }

    /// The image's final tree from the layers' members, whiteouts applied: each path (relative,
    /// without a leading `/`) with its layer and member.
    fn final_view(&self) -> R<std::collections::BTreeMap<String, (usize, Member)>> {
        let mut tree: std::collections::BTreeMap<String, (usize, Member)> =
            std::collections::BTreeMap::new();
        let under =
            |tree: &mut std::collections::BTreeMap<String, (usize, Member)>, p: &str, me: bool| {
                let pre = format!("{p}/");
                let gone: Vec<String> = tree
                    .range(pre.clone()..)
                    .take_while(|(k, _)| k.starts_with(&pre))
                    .map(|(k, _)| k.clone())
                    .collect();
                for k in gone {
                    tree.remove(&k);
                }
                if me {
                    tree.remove(p);
                }
            };
        for (li, mems) in self.all_members()?.iter().enumerate() {
            for mi in mems {
                let n = norm_rel(&mi.name);
                let (dir, base) = match n.rsplit_once('/') {
                    Some((d, b)) => (d.to_string(), b),
                    None => (String::new(), n.as_str()),
                };
                if base == ".wh..wh..opq" {
                    under(&mut tree, &dir, false);
                } else if let Some(t) = base.strip_prefix(".wh.") {
                    let p = if dir.is_empty() {
                        t.to_string()
                    } else {
                        format!("{dir}/{t}")
                    };
                    under(&mut tree, &p, true);
                }
            }
            for mi in mems {
                let n = norm_rel(&mi.name);
                if n.is_empty() || n.rsplit('/').next().unwrap_or("").starts_with(".wh.") {
                    continue;
                }
                if !mi.isdir() {
                    under(&mut tree, &n, false);
                }
                tree.insert(n, (li, mi.clone()));
            }
        }
        Ok(tree)
    }

    /// What the regular member `mi` of layer `li` carries ([`crate::entropy::scan_reader`]); a
    /// hard link reads its target in the same layer.
    fn scan_member(
        &self,
        li: usize,
        mi: &Member,
        env_fips: bool,
    ) -> R<Option<crate::entropy::Carries>> {
        let mut mi = mi.clone();
        if mi.islnk() {
            let target = norm_rel(&mi.linkname);
            let Some(t) = self
                .all_members()?
                .get(li)
                .and_then(|m| m.iter().find(|x| norm_rel(&x.name) == target && x.isreg()))
            else {
                return Ok(None);
            };
            mi = t.clone();
        }
        if !mi.isreg() {
            return Ok(None);
        }
        let (name, _) = &self.layers[li];
        let mut f = tarball::Forward::new(std::io::BufReader::with_capacity(
            1 << 20,
            self.layer_reader(name)?,
        ));
        f.seek(SeekFrom::Start(mi.offset_data))
            .map_err(|e| format!("{}: layer {name}: {e}", self.path))?;
        let mut body = f.take(mi.size);
        crate::entropy::scan_reader(&mut body, env_fips)
            .map_err(|e| format!("{}: layer {name}: {e}", self.path))
    }

    /// The layer `name`, decompressed (gzip, zstd or plain).
    fn layer_reader(&self, name: &str) -> R<Box<dyn Read>> {
        let mut raw = self.src.open(&self.path, name)?;
        let mut head = Vec::new();
        (&mut raw)
            .take(4)
            .read_to_end(&mut head)
            .map_err(|e| e.to_string())?;
        let cat = std::io::Cursor::new(head.clone()).chain(raw);
        Ok(if head.len() >= 2 && head[..2] == [0x1f, 0x8b] {
            Box::new(flate2::read::MultiGzDecoder::new(cat))
        } else if head == ZSTD_MAGIC {
            Box::new(Zstd::new(std::io::BufReader::with_capacity(1 << 20, cat)))
        } else {
            Box::new(cat)
        })
    }

    /// The members of the layer `name`, decompressed.
    fn layer_members(&self, name: &str) -> R<Vec<Member>> {
        let r = self.layer_reader(name)?;
        let mut f = tarball::Forward::new(std::io::BufReader::with_capacity(1 << 20, r));
        tarball::members(&mut f)
    }

    /// Milestone 496 (tentative number): regular files of the image's final tree, read from the
    /// layers without unpacking them (whiteouts applied, symbolic links followed inside the
    /// image, a hard link read as its target): each of `paths` (absolute) as (its path in the
    /// tree, its bytes), or None when the tree lacks it or it is no regular file of at most
    /// `max` bytes. Every layer's members are read once.
    pub fn read_files(&self, paths: &[String], max: u64) -> R<Vec<Option<ImageFile>>> {
        let t = self.tree_view()?;
        paths.iter().map(|p| t.read(p, max)).collect()
    }

    /// The image's final tree as the layers' members (whiteouts applied), read once, for
    /// [`TreeView::read`] and [`TreeView::glob`] (Milestone 501, tentative number).
    pub fn tree_view(&self) -> R<TreeView<'_>> {
        use std::collections::BTreeMap;
        let mut view: BTreeMap<String, (usize, Member)> = BTreeMap::new();
        let under = |view: &mut BTreeMap<String, (usize, Member)>, p: &str, me: bool| {
            let pre = format!("{p}/");
            let gone: Vec<String> = view
                .range(pre.clone()..)
                .take_while(|(k, _)| k.starts_with(&pre))
                .map(|(k, _)| k.clone())
                .collect();
            for k in gone {
                view.remove(&k);
            }
            if me {
                view.remove(p);
            }
        };
        for (li, (name, _)) in self.layers.iter().enumerate() {
            let mems = self.layer_members(name)?;
            for mi in &mems {
                let n = tree_rel(&mi.name);
                let (dir, base) = match n.rsplit_once('/') {
                    Some((d, b)) => (d.to_string(), b.to_string()),
                    None => (String::new(), n.clone()),
                };
                if base == ".wh..wh..opq" {
                    under(&mut view, &dir, false);
                } else if let Some(t) = base.strip_prefix(".wh.") {
                    let p = if dir.is_empty() {
                        t.to_string()
                    } else {
                        format!("{dir}/{t}")
                    };
                    under(&mut view, &p, true);
                }
            }
            for mi in mems {
                let n = tree_rel(&mi.name);
                if n.is_empty() || n.rsplit('/').next().unwrap_or("").starts_with(".wh.") {
                    continue;
                }
                if !mi.isdir() {
                    under(&mut view, &n, false);
                }
                view.insert(n, (li, mi));
            }
        }
        Ok(TreeView { img: self, view })
    }

    fn config_section(&self) -> Value {
        sget(&self.config, "config")
            .filter(|c| py::truthy(c))
            .cloned()
            .unwrap_or(Value::Object(Map::new()))
    }
}

/// A path of an image's tree without its leading slash and without `.` parts.
fn tree_rel(n: &str) -> String {
    n.split('/')
        .filter(|c| !c.is_empty() && *c != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// An image's final tree, from [`Image::tree_view`]: each path's layer and member.
pub struct TreeView<'a> {
    img: &'a Image,
    view: std::collections::BTreeMap<String, (usize, Member)>,
}

impl TreeView<'_> {
    /// A path with its symbolic links followed, part by part, inside the image.
    fn resolve(&self, p: &str) -> Option<String> {
        let mut todo: std::collections::VecDeque<String> =
            p.split('/').map(str::to_string).collect();
        let mut done: Vec<String> = Vec::new();
        let mut hops = 0;
        while let Some(c) = todo.pop_front() {
            if c.is_empty() || c == "." {
                continue;
            }
            if c == ".." {
                done.pop();
                continue;
            }
            done.push(c);
            let cur = done.join("/");
            let (_, m) = self.view.get(&cur)?;
            if m.issym() {
                hops += 1;
                if hops > 16 {
                    return None;
                }
                done.pop();
                if m.linkname.starts_with('/') {
                    done.clear();
                }
                for (i, t) in m.linkname.split('/').enumerate() {
                    todo.insert(i, t.to_string());
                }
            }
        }
        Some(done.join("/"))
    }

    /// The regular file at `p` (absolute) as (its path in the tree, its bytes), or None when the
    /// tree lacks it or it is no regular file of at most `max` bytes.
    pub fn read(&self, p: &str, max: u64) -> R<Option<ImageFile>> {
        let got = self.resolve(p).and_then(|r| {
            let (li, m) = self.view.get(&r)?;
            let (li, m) = if m.islnk() {
                let t = self.view.get(&tree_rel(&m.linkname))?;
                (t.0, t.1.clone())
            } else {
                (*li, m.clone())
            };
            (m.isreg() && m.size <= max).then_some((r, li, m))
        });
        let Some((r, li, m)) = got else {
            return Ok(None);
        };
        let mut f = tarball::Forward::new(self.img.layer_reader(&self.img.layers[li].0)?);
        f.seek(SeekFrom::Start(m.offset_data))
            .map_err(|e| e.to_string())?;
        let mut b = Vec::new();
        (&mut f)
            .take(m.size)
            .read_to_end(&mut b)
            .map_err(|e| e.to_string())?;
        Ok(Some((format!("/{r}"), b)))
    }

    /// Milestone 501 (tentative number): the tree's paths (absolute, sorted) that match `pat`,
    /// whose `*` parts stand for any one name (`/etc/s6/*/run`); the parts before the first `*`
    /// have their symbolic links followed.
    pub fn glob(&self, pat: &str) -> Vec<String> {
        let parts: Vec<&str> = pat.split('/').filter(|x| !x.is_empty()).collect();
        let Some(star) = parts.iter().position(|x| *x == "*") else {
            return vec![format!("/{}", parts.join("/"))];
        };
        let Some(dir) = self.resolve(&parts[..star].join("/")) else {
            return Vec::new();
        };
        let pre = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let rest = &parts[star..];
        let mut out: Vec<String> = self
            .view
            .range(pre.clone()..)
            .take_while(|(k, _)| k.starts_with(&pre))
            .map(|(k, _)| &k[pre.len()..])
            .filter(|k| {
                let ks: Vec<&str> = k.split('/').collect();
                ks.len() == rest.len() && ks.iter().zip(rest).all(|(a, b)| *b == "*" || a == b)
            })
            .map(|k| format!("/{pre}{k}"))
            .collect();
        out.sort();
        out
    }
}

/// The first 4 bytes of a zstd frame.
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xb5, 0x2f, 0xfd];

/// Milestone 413: a zstd-compressed layer, uncompressed, as one reader: every frame in turn, and
/// skippable frames skipped (one stream may hold several frames, and zstd:chunked layers end in
/// skippable ones). The decoder is ruzstd's, pure Rust, so the static Linux release needs no C
/// library. It does not check the frames' own checksums; the layer's diff_id is checked instead.
/// n8nio/n8n:2.49.9 has five zstd layers, and hydo-build 0.9.0 refused them.
struct Zstd<Rd: std::io::BufRead> {
    src: Rd,
    dec: ruzstd::FrameDecoder,
    /// a frame is being decoded
    live: bool,
}

impl<Rd: std::io::BufRead> Zstd<Rd> {
    fn new(src: Rd) -> Zstd<Rd> {
        Zstd {
            src,
            dec: ruzstd::FrameDecoder::new(),
            live: false,
        }
    }
}

fn zstd_err(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(format!("zstd: {e}"))
}

impl<Rd: std::io::BufRead> Read for Zstd<Rd> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            if !self.live {
                // the next frame, or the end of the stream
                if self.src.fill_buf()?.is_empty() {
                    return Ok(0);
                }
                match self.dec.reset(&mut self.src) {
                    Ok(()) => self.live = true,
                    Err(ruzstd::frame_decoder::FrameDecoderError::ReadFrameHeaderError(
                        ruzstd::frame::ReadFrameHeaderError::SkipFrame { length, .. },
                    )) => {
                        let n = std::io::copy(
                            &mut (&mut self.src).take(u64::from(length)),
                            &mut std::io::sink(),
                        )?;
                        if n != u64::from(length) {
                            return Err(zstd_err("a skippable frame ends early"));
                        }
                    }
                    Err(e) => return Err(zstd_err(e)),
                }
                continue;
            }
            while self.dec.can_collect() < buf.len() && !self.dec.is_finished() {
                let more = buf.len() - self.dec.can_collect();
                self.dec
                    .decode_blocks(
                        &mut self.src,
                        ruzstd::BlockDecodingStrategy::UptoBytes(more),
                    )
                    .map_err(zstd_err)?;
            }
            let n = self.dec.read(buf)?;
            if n > 0 {
                return Ok(n);
            }
            if self.dec.is_finished() {
                self.live = false;
            }
        }
    }
}

/// A reader that hashes what passes through it.
struct HashReader<Rd: Read> {
    inner: Rd,
    h: crate::sha::Sha,
}

impl<Rd: Read> Read for HashReader<Rd> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.h.update(&buf[..n]);
        Ok(n)
    }
}

/// `_layer_to_file`: the layer, uncompressed, in `out`; checks the blob digest and the diff_id.
fn layer_to_file(
    img: &Image,
    name: &str,
    digest: Option<&str>,
    diff_id: Option<&str>,
    out: &Path,
) -> R<()> {
    let raw = img.src.open(&img.path, name)?;
    let mut hr = HashReader {
        inner: raw,
        h: crate::sha::Sha::new(),
    };
    let mut head = Vec::new();
    (&mut hr)
        .take(4)
        .read_to_end(&mut head)
        .map_err(|e| e.to_string())?;
    let uh = {
        let mut fo = File::create(out).map_err(|e| e.to_string())?;
        let mut uh = crate::sha::Sha::new();
        let mut copy = |r: &mut dyn Read| -> R<()> {
            let mut buf = vec![0u8; 1 << 20];
            loop {
                let n = r
                    .read(&mut buf)
                    .map_err(|e| format!("{}: layer {name}: {e}", img.path))?;
                if n == 0 {
                    return Ok(());
                }
                uh.update(&buf[..n]);
                fo.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            }
        };
        let cat = std::io::Cursor::new(head.clone()).chain(&mut hr);
        if head.len() >= 2 && head[..2] == [0x1f, 0x8b] {
            let mut d = flate2::read::MultiGzDecoder::new(cat);
            copy(&mut d)?;
        } else if head == ZSTD_MAGIC {
            // Milestone 413: the buffer holds only bytes that the hash has seen; the rest of
            // the blob is hashed below
            let mut d = Zstd::new(std::io::BufReader::with_capacity(1 << 20, cat));
            copy(&mut d)?;
        } else {
            let mut c = cat;
            copy(&mut c)?;
        }
        uh
    };
    std::io::copy(&mut hr, &mut std::io::sink()).map_err(|e| e.to_string())?;
    if let Some(d) = digest.filter(|d| !d.is_empty()) {
        if format!("sha256:{}", hr.h.hex()) != d {
            return Err(format!(
                "{}: layer {name}: content does not match its digest {d}",
                img.path
            ));
        }
    }
    if let Some(d) = diff_id.filter(|d| !d.is_empty()) {
        if format!("sha256:{}", uh.hex()) != d {
            return Err(format!(
                "{}: layer {name}: uncompressed content does not match rootfs.diff_id {d}",
                img.path
            ));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ flattening the layers
/// `(S_IFMT, mode, uid, gid)` of an image file as the layer tar gives it.
pub type MetaEntry = (u32, i64, i64, i64);

/// An image root being assembled on the build host (`_Tree`).
struct Tree {
    root: PathBuf,
    meta: HashMap<String, MetaEntry>,
    skipped: u64,
    /// Entries whose name (or link target) has a character the root's tools cannot carry (`"`,
    /// a backslash, a newline), left out (Milestone 253; before, such an image was refused).
    /// Ubuntu's systemd units have such names (`system-systemd\x2dcryptsetup.slice`).
    odd_names: Vec<String>,
}

/// Where a regular file of a layer comes from or also goes (Milestone 453, tentative number).
#[derive(Clone, Copy)]
enum Blob<'a> {
    /// The tar only.
    None,
    /// The tar, and the file is linked into a kept layer here.
    Into(&'a Path),
    /// A kept layer's file, linked into the tree.
    From(&'a Path),
}

/// Milestone 453 (tentative number): the unpacked layers that an x86_64 build keeps for the next
/// build in its folder (`<build folder>/layers/<the layer's uncompressed digest>/`), so a build
/// after a change of the manifest links each layer's regular files instead of decompressing and
/// writing them again. A kept file is the tree's own file under a second name, so it takes no
/// room besides the root tree, and every name a build gives it is a name of one file whose bytes
/// no step of the build rewrites in place (`root.fix_pyc` and `tls:` write a new file,
/// [`fsx::replace_file`]). A layer that one build applies twice (two images that share it, each
/// with its own tree) is linked once and unpacked as before the second time, so the two trees
/// keep files of their own, as `mke2fs -d` then copies them. `HYDO_LAYER_CACHE=0` turns it off.
pub struct LayerCache {
    dir: PathBuf,
    /// The layers this build applied, by their digest.
    used: std::collections::HashSet<String>,
    /// Layers applied from the kept files, and layers kept.
    pub linked: usize,
    pub kept: usize,
}

impl LayerCache {
    /// The cache in `dir` for a tree under `root`; None when the two are on different file
    /// systems (no hard links between them).
    pub fn new(dir: &Path, root: &Path) -> Option<LayerCache> {
        use std::os::unix::fs::MetadataExt;
        fs::create_dir_all(dir).ok()?;
        let a = fs::metadata(dir).ok()?.dev();
        let b = fs::metadata(root.parent().unwrap_or(root)).ok()?.dev();
        (a == b).then(|| LayerCache {
            dir: dir.to_path_buf(),
            used: Default::default(),
            linked: 0,
            kept: 0,
        })
    }

    const MEMBERS: &'static str = "members.json";

    fn write_members(dir: &Path, mems: &[Member]) -> R<()> {
        let v: Vec<Value> = mems
            .iter()
            .map(|m| serde_json::json!([m.name, m.kind, m.mode, m.uid, m.gid, m.size, m.linkname]))
            .collect();
        let tmp = dir.join(".members.tmp");
        fs::write(&tmp, Value::Array(v).to_string()).map_err(|e| e.to_string())?;
        fs::rename(&tmp, dir.join(Self::MEMBERS)).map_err(|e| e.to_string())
    }

    /// The members of a kept layer when every regular file is there with its size; None for a
    /// layer not kept, or kept incompletely.
    fn read_members(dir: &Path) -> Option<Vec<Member>> {
        let v: Vec<Value> =
            serde_json::from_str(&fs::read_to_string(dir.join(Self::MEMBERS)).ok()?).ok()?;
        let mut out = Vec::with_capacity(v.len());
        for (i, x) in v.iter().enumerate() {
            let a = x.as_array()?;
            let m = Member {
                name: a.first()?.as_str()?.to_string(),
                kind: a.get(1)?.as_u64()? as u8,
                mode: a.get(2)?.as_i64()?,
                uid: a.get(3)?.as_i64()?,
                gid: a.get(4)?.as_i64()?,
                size: a.get(5)?.as_u64()?,
                linkname: a.get(6)?.as_str()?.to_string(),
                offset_data: 0,
            };
            if m.isreg()
                && !Tree::odd(&m.name)
                && !py::basename(m.name.trim_end_matches('/')).starts_with(".wh.")
            {
                let f = fs::symlink_metadata(dir.join("f").join(i.to_string())).ok()?;
                if !f.is_file() || f.len() != m.size {
                    return None;
                }
            }
            out.push(m);
        }
        Some(out)
    }

    /// The folder of the layer `diff` (`sha256:<hex>`) for this build: Some((folder, members))
    /// to link it, Some((folder, None)) to unpack and keep it, None to unpack it only (a second
    /// use in this build, or no digest).
    fn take(&mut self, diff: &str) -> Option<(PathBuf, Option<Vec<Member>>)> {
        let hex = diff.strip_prefix("sha256:")?;
        if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        if !self.used.insert(hex.to_string()) {
            return None;
        }
        let d = self.dir.join(hex);
        match Self::read_members(&d) {
            Some(m) => Some((d, Some(m))),
            None => {
                let _ = fs::remove_dir_all(&d);
                Some((d, None))
            }
        }
    }

    /// Remove the kept layers this build did not use.
    pub fn prune(&self) {
        if let Ok(rd) = fs::read_dir(&self.dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().into_owned();
                if !self.used.contains(&n) {
                    let _ = fs::remove_dir_all(e.path());
                }
            }
        }
    }
}

fn rjoin(parts: &[String]) -> String {
    parts.join("/")
}

impl Tree {
    fn new(root: PathBuf) -> R<Tree> {
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let mut meta = HashMap::new();
        meta.insert(String::new(), (S_IFDIR, 0o755, 0, 0));
        Ok(Tree {
            root,
            meta,
            skipped: 0,
            odd_names: Vec::new(),
        })
    }

    fn abs(&self, rel: &str) -> PathBuf {
        if rel.is_empty() {
            self.root.clone()
        } else {
            self.root.join(rel)
        }
    }

    fn parts(name: &str) -> R<Vec<String>> {
        let p: Vec<String> = name
            .split('/')
            .filter(|x| !x.is_empty() && *x != ".")
            .map(str::to_string)
            .collect();
        if p.iter().any(|x| x == "..") {
            return Err(format!("unsafe path in a layer: {}", py::repr_str(name)));
        }
        if p.iter()
            .any(|x| x.contains('"') || x.contains('\n') || x.contains('\\'))
        {
            return Err(format!(
                "unsupported character in a layer path: {}",
                py::repr_str(name)
            ));
        }
        Ok(p)
    }

    fn resolve_dir(&mut self, comps: &[String], create: bool) -> R<Option<Vec<String>>> {
        let mut out: Vec<String> = Vec::new();
        let mut todo: std::collections::VecDeque<String> = comps.iter().cloned().collect();
        let mut hops = 0;
        while let Some(c) = todo.pop_front() {
            if c.is_empty() || c == "." {
                continue;
            }
            if c == ".." {
                out.pop();
                continue;
            }
            let mut cand = out.clone();
            cand.push(c.clone());
            let p = self.abs(&rjoin(&cand));
            if is_link(&p) {
                hops += 1;
                if hops > 40 {
                    return Err(format!("symlink loop under {}", rjoin(&cand)));
                }
                let t = fs::read_link(&p).map_err(|e| e.to_string())?;
                let t = t.to_string_lossy().into_owned();
                if t.starts_with('/') {
                    out.clear();
                }
                for x in t.split('/').rev() {
                    todo.push_front(x.to_string());
                }
                continue;
            }
            if !lexists(&p) {
                if !create {
                    return Ok(None);
                }
                mkdir755(&p)?;
                self.meta.insert(rjoin(&cand), (S_IFDIR, 0o755, 0, 0));
            } else if !p.is_dir() {
                return Err(format!(
                    "a layer puts a file below {}, which is not a directory",
                    rjoin(&cand)
                ));
            }
            out.push(c);
        }
        Ok(Some(out))
    }

    fn remove(&mut self, rel: &str) -> R<()> {
        let p = self.abs(rel);
        let dir = p.is_dir() && !is_link(&p);
        if dir {
            fs::remove_dir_all(&p).map_err(|e| e.to_string())?;
        } else if lexists(&p) {
            fs::remove_file(&p).map_err(|e| e.to_string())?;
        }
        // Milestone 527 (tentative number): only a folder has entries below it. Before, every
        // removal looked at every entry of the tree, and a layer that writes each file of the
        // layers below it again (a `chown -R` of Flowise's 4,273 MiB tree) took hours
        if dir {
            let pre = format!("{rel}/");
            self.meta.retain(|k, _| !(k == rel || k.starts_with(&pre)));
        } else {
            self.meta.remove(rel);
        }
        Ok(())
    }

    /// Does a layer path have a character the root cannot carry?
    fn odd(name: &str) -> bool {
        name.contains('"') || name.contains('\n') || name.contains('\\')
    }

    /// `drop:` (Milestone 434): remove the image's path `p` (relative to the root) and what is
    /// under it, as a whiteout file of a later layer does; a path the image lacks is no error.
    fn drop_path(&mut self, p: &str) -> R<()> {
        let (dir, base) = p.rsplit_once('/').unwrap_or(("", p));
        if dir.is_empty() {
            self.whiteout(&format!(".wh.{base}"))
        } else {
            self.whiteout(&format!("{dir}/.wh.{base}"))
        }
    }

    fn whiteout(&mut self, name: &str) -> R<()> {
        if Tree::odd(name) {
            return Ok(());
        }
        let p = Tree::parts(name)?;
        let Some(base) = p.last().cloned() else {
            return Ok(());
        };
        let Some(d) = self.resolve_dir(&p[..p.len() - 1], false)? else {
            return Ok(());
        };
        if base == ".wh..wh..opq" {
            let dp = self.abs(&rjoin(&d));
            let mut names: Vec<String> = fs::read_dir(&dp)
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            for n in names {
                let mut r = d.clone();
                r.push(n);
                self.remove(&rjoin(&r))?;
            }
        } else if let Some(t) = base.strip_prefix(".wh.") {
            let mut r = d.clone();
            r.push(t.to_string());
            self.remove(&rjoin(&r))?;
        }
        Ok(())
    }

    fn add(&mut self, tarf: Option<&mut File>, mi: &Member, blob: Blob<'_>) -> R<()> {
        if Tree::odd(&mi.name) || ((mi.islnk() || mi.issym()) && Tree::odd(&mi.linkname)) {
            self.odd_names.push(mi.name.clone());
            return Ok(());
        }
        let p = Tree::parts(&mi.name)?;
        if p.is_empty() {
            self.meta
                .insert(String::new(), (S_IFDIR, mi.mode & 0o7777, mi.uid, mi.gid));
            return Ok(());
        }
        let d = self
            .resolve_dir(&p[..p.len() - 1], true)?
            .unwrap_or_default();
        let mut rv = d.clone();
        rv.push(p[p.len() - 1].clone());
        let rel = rjoin(&rv);
        let dst = self.abs(&rel);
        if mi.isdir() {
            if !dst.is_dir() || is_link(&dst) {
                if lexists(&dst) {
                    self.remove(&rel)?;
                }
                mkdir755(&dst)?;
            }
            self.meta
                .insert(rel, (S_IFDIR, mi.mode & 0o7777, mi.uid, mi.gid));
            return Ok(());
        }
        if mi.isfifo() {
            // Milestone 316: a FIFO is a plain inode that a program of the image may need (made
            // with `mkfifo` in its build). The tree on the build host holds an empty file in its
            // place, which the image's writers turn into a FIFO by its meta: the cpio writer
            // (cpio::archive) and the ext4 pass (fix_ext4). A device node stays left out.
            if lexists(&dst) {
                self.remove(&rel)?;
            }
            File::create(&dst).map_err(|e| e.to_string())?;
            fsx::chmod(&dst, 0o644).map_err(|e| e.message())?;
            self.meta
                .insert(rel, (S_IFIFO, mi.mode & 0o7777, mi.uid, mi.gid));
            return Ok(());
        }
        if !(mi.isreg() || mi.issym() || mi.islnk()) {
            self.skipped += 1;
            return Ok(());
        }
        if lexists(&dst) {
            self.remove(&rel)?;
        }
        if mi.issym() {
            std::os::unix::fs::symlink(&mi.linkname, &dst).map_err(|e| e.to_string())?;
            self.meta.insert(rel, (S_IFLNK, 0o777, mi.uid, mi.gid));
        } else if mi.islnk() {
            let tp = Tree::parts(&mi.linkname)?;
            let (td, trel) = if tp.is_empty() {
                (Some(Vec::new()), String::new())
            } else {
                let td = self.resolve_dir(&tp[..tp.len() - 1], false)?;
                let mut t = td.clone().unwrap_or_default();
                t.push(tp[tp.len() - 1].clone());
                (td, rjoin(&t))
            };
            let ta = self.abs(&trel);
            if td.is_none() || !lexists(&ta) || (ta.is_dir() && !is_link(&ta)) {
                return Err(format!(
                    "hard link {} -> {}: target missing",
                    mi.name, mi.linkname
                ));
            }
            fs::hard_link(&ta, &dst).map_err(|e| e.to_string())?;
            let m = self.meta.get(&trel).copied().unwrap_or((
                S_IFREG,
                mi.mode & 0o7777,
                mi.uid,
                mi.gid,
            ));
            self.meta.insert(rel, m);
        } else {
            match (blob, tarf) {
                // Milestone 453 (tentative number): the file a kept layer holds (see LayerCache)
                (Blob::From(b), _) => fs::hard_link(b, &dst).map_err(|e| e.to_string())?,
                (_, Some(tarf)) => {
                    tarf.seek(SeekFrom::Start(mi.offset_data))
                        .map_err(|e| e.to_string())?;
                    let fo = File::create(&dst).map_err(|e| e.to_string())?;
                    let mut w = std::io::BufWriter::with_capacity(1 << 20, fo);
                    let mut r =
                        std::io::BufReader::with_capacity(1 << 20, (&mut *tarf).take(mi.size));
                    std::io::copy(&mut r, &mut w).map_err(|e| e.to_string())?;
                    w.flush().map_err(|e| e.to_string())?;
                }
                (_, None) => return Err(format!("{}: no layer to read it from", mi.name)),
            }
            let mode = 0o644 | if mi.mode & 0o111 != 0 { 0o111 } else { 0 };
            fsx::chmod(&dst, mode).map_err(|e| e.message())?;
            if let Blob::Into(b) = blob {
                fs::hard_link(&dst, b).map_err(|e| e.to_string())?;
            }
            self.meta
                .insert(rel, (S_IFREG, mi.mode & 0o7777, mi.uid, mi.gid));
        }
        Ok(())
    }

    /// Apply the layer tar `path`. With `keep`, the layer's regular files are also linked into
    /// that folder of a [`LayerCache`] (`f/<member number>`), and its members listed there last.
    fn apply_layer(&mut self, path: &Path, keep: Option<&Path>) -> R<()> {
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        let mems = tarball::members(&mut f)?;
        if let Some(k) = keep {
            fs::create_dir_all(k.join("f")).map_err(|e| e.to_string())?;
        }
        let base = |n: &str| -> String { py::basename(n.trim_end_matches('/')) };
        for mi in &mems {
            if base(&mi.name).starts_with(".wh.") {
                self.whiteout(mi.name.trim_end_matches('/'))?;
            }
        }
        for (i, mi) in mems.iter().enumerate() {
            if !base(&mi.name).starts_with(".wh.") {
                let b = keep.map(|k| k.join("f").join(i.to_string()));
                let blob = match &b {
                    Some(b) => Blob::Into(b),
                    None => Blob::None,
                };
                self.add(Some(&mut f), mi, blob)?;
            }
        }
        if let Some(k) = keep {
            LayerCache::write_members(k, &mems)?;
        }
        Ok(())
    }

    /// Milestone 453 (tentative number): apply a layer that a [`LayerCache`] keeps, member for
    /// member as [`Tree::apply_layer`] applies its tar, each regular file linked from the kept
    /// file instead of written from the tar.
    fn apply_kept(&mut self, dir: &Path, mems: &[Member]) -> R<()> {
        let base = |n: &str| -> String { py::basename(n.trim_end_matches('/')) };
        for mi in mems {
            if base(&mi.name).starts_with(".wh.") {
                self.whiteout(mi.name.trim_end_matches('/'))?;
            }
        }
        for (i, mi) in mems.iter().enumerate() {
            if !base(&mi.name).starts_with(".wh.") {
                let b = dir.join("f").join(i.to_string());
                self.add(None, mi, Blob::From(&b))?;
            }
        }
        Ok(())
    }

    fn put_file(&mut self, rel: &str, content: &[u8], mode: i64) -> R<()> {
        let comps: Vec<String> = rel.split('/').map(str::to_string).collect();
        let d = self
            .resolve_dir(&comps[..comps.len() - 1], true)?
            .unwrap_or_default();
        let mut rv = d;
        rv.push(comps[comps.len() - 1].clone());
        let r = rjoin(&rv);
        if lexists(&self.abs(&r)) {
            self.remove(&r)?;
        }
        fs::write(self.abs(&r), content).map_err(|e| e.to_string())?;
        let m = 0o644 | if mode & 0o111 != 0 { 0o111 } else { 0 };
        fsx::chmod(&self.abs(&r), m).map_err(|e| e.message())?;
        self.meta.insert(r, (S_IFREG, mode, 0, 0));
        Ok(())
    }

    fn ensure_dir(&mut self, rel: &str, mode: i64) -> R<()> {
        let p = self.abs(rel);
        if is_link(&p) || (lexists(&p) && !p.is_dir()) {
            return Err(format!(
                "the image has /{rel}, but not as a directory; hydo bind-mounts the guest's /{rel} there"
            ));
        }
        if !p.is_dir() {
            mkdir755(&p)?;
            self.meta.insert(rel.to_string(), (S_IFDIR, mode, 0, 0));
        }
        Ok(())
    }

    /// Whether `user` is a user id alone (digits, no group) that the image's /etc/passwd does not
    /// name ([`OciService::nameless_uid`]).
    fn nameless_uid(&self, user: &str) -> bool {
        if user.is_empty() || !user.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let Ok(b) = fs::read(self.abs("etc/passwd")) else {
            return true;
        };
        let t = String::from_utf8_lossy(&b);
        !crate::splitlines(&t).iter().any(|line| {
            let x: Vec<&str> = line.split(':').collect();
            x.len() >= 3 && x[2] == user
        })
    }

    /// Milestone 495 (tentative number): the numbers `<uid>:<gid>` of the user that a service
    /// runs as (`user`, `name`, `uid`, `name:group` or `uid:gid`), from the image's
    /// `/etc/passwd` and `/etc/group`, for a mount's `owner: user`. The group is the one that
    /// the service gets: the named group, else the user's group in `/etc/passwd`, else for a user
    /// id that the image does not name the group 0 when `root_group`
    /// ([`OciService::run_as`]), else the group of the user's own number, as busybox's `chpst`
    /// gives it. An empty user is root.
    fn owner_of(&self, user: &str, root_group: bool) -> R<String> {
        let num = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
        let (u, g) = match user.split_once(':') {
            Some((u, g)) => (u.trim(), Some(g.trim())),
            None => (user.trim(), None),
        };
        if u.is_empty() {
            return Ok("0:0".into());
        }
        let read = |f: &str| -> Vec<Vec<String>> {
            fs::read(self.abs(f))
                .map(|b| {
                    crate::splitlines(&String::from_utf8_lossy(&b))
                        .iter()
                        .map(|l| l.split(':').map(str::to_string).collect())
                        .collect()
                })
                .unwrap_or_default()
        };
        let pw = read("etc/passwd");
        let entry = pw
            .iter()
            .find(|x| x.len() >= 4 && (x[0] == u || (num(u) && x[2] == u)));
        let uid = match (num(u), entry) {
            (true, _) => u.to_string(),
            (false, Some(x)) => x[2].clone(),
            (false, None) => {
                return Err(format!(
                    "mounts: owner: user: the image's /etc/passwd does not name the user {u}"
                ))
            }
        };
        let gid = match g.filter(|g| !g.is_empty()) {
            Some(g) if num(g) => g.to_string(),
            Some(g) => match read("etc/group").iter().find(|x| x.len() >= 3 && x[0] == g) {
                Some(x) => x[2].clone(),
                None => {
                    return Err(format!(
                        "mounts: owner: user: the image's /etc/group does not name the group {g}"
                    ))
                }
            },
            None => match entry {
                Some(x) => x[3].clone(),
                None if root_group => "0".into(),
                None => uid.clone(),
            },
        };
        Ok(format!("{uid}:{gid}"))
    }

    /// The home directory of user (name or uid) from the image's /etc/passwd ("/" if unknown).
    fn home_of(&self, user: &str) -> String {
        if user.is_empty() {
            return "/root".into();
        }
        let name = user.split(':').next().unwrap_or("");
        if let Ok(b) = fs::read(self.abs("etc/passwd")) {
            let t = String::from_utf8_lossy(&b);
            for line in crate::splitlines(&t) {
                let x: Vec<&str> = line.split(':').collect();
                if x.len() >= 6 && (x[0] == name || x[2] == name) {
                    return if x[5].is_empty() {
                        "/".into()
                    } else {
                        x[5].to_string()
                    };
                }
            }
        }
        "/".into()
    }
}

fn mkdir755(p: &Path) -> R<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .mode(0o755)
        .create(p)
        .map_err(|e| e.to_string())
}

// ------------------------------------------------------------------ manifest side
/// One image service, as `prepare` leaves it for `stage`.
pub struct OciService {
    /// The tree key: the service's name, or `<service>@<version>` for a version of it
    /// (Milestone 392): its root is `/oci/<svc>` and its scripts are in `/etc/hydo/oci/<svc>/`.
    pub svc: String,
    /// The service's name (the same as `svc` but for a version).
    pub service: String,
    /// The version of a version's tree (None for the service's own image).
    pub version: Option<String>,
    /// Whether the service has versions (`services[].versions`, Milestone 392): its launchers
    /// write which tree runs, for `hydo-oci`.
    pub versioned: bool,
    pub path: String,
    pub img: Image,
    pub final_cmd: String,
    pub env: Vec<(String, String)>,
    pub workdir: String,
    pub user: String,
    pub mounts: Vec<Mount>,
    /// `writable: true`: the service's root is a writable copy of the image (its layer) on the
    /// data disk, bound over `/oci/<service>` at the first start of every boot.
    pub writable: bool,
    /// `writable: overlay` (Milestone 434): the service's root is an overlay file system over
    /// its tree in the root, with the writable layer ([`upper_dir`]) on the data disk, mounted on
    /// `/oci/<service>` at the first start of every boot. `writable` is false then.
    pub overlay: bool,
    /// `drop:` (Milestone 434): the image's paths that the build leaves out of the tree.
    pub drop: Vec<String>,
    /// `own_parent:` (Milestone 428): the program starts under a parent process of its own
    /// ([`PARENT`]); None: the image's fingerprint epoch decides
    /// ([`hydo_image::EpochDefaults::oci_own_parent`]).
    pub own_parent: Option<bool>,
    /// `pid_namespace: true` (Milestone 443, tentative number): the program is process 1 of a
    /// PID namespace of its own, with its own `/proc`, as in a container ([`PIDNS_PARENT`]).
    pub pid_namespace: bool,
    /// `guest.resolv_conf` (Milestone 431): the tree gets the guest's /etc/resolv.conf
    /// ([`crate::shell::RESOLV_CONF`]); None: the epoch this hydo builds at decides
    /// ([`hydo_image::EpochDefaults::resolv_conf`]).
    pub resolv_conf: Option<bool>,
    /// `guest.ready_as_user` (Milestone 431): the `hydo-oci` helper runs a command of the
    /// service's own readiness check (`HYDO_PROBE=<service>`) as the service's user; None: the
    /// image's fingerprint epoch decides ([`hydo_image::EpochDefaults::ready_as_user`]).
    pub ready_as_user: Option<bool>,
    /// `guest.hostname_env` (Milestone 512, tentative number): the launcher and the `hydo-oci`
    /// helper give the service's programs the variable `HOSTNAME`, the host name they run under,
    /// unless the image or `env:` sets it; None: the image's fingerprint epoch decides
    /// ([`hydo_image::EpochDefaults::oci_hostname_env`]).
    pub hostname_env: Option<bool>,
    /// `guest.hosts_own_name` (Milestone 482, tentative number): the line of the tree's
    /// /etc/hosts that names the guest's own host name (`127.0.1.1 hvm`), or None
    /// ([`crate::shell::own_name_line`], [`hydo_image::EpochDefaults::hosts_own_name`]).
    pub own_name: Option<String>,
    /// Milestone 488 (tentative number): each service has its own host name in a UTS namespace
    /// of its own ([`crate::shell::service_hostnames_on`]), so `hydo-oci` enters it too.
    pub uts: bool,
    /// Whether `user` is a user id alone that the image's `/etc/passwd` does not name (Milestone
    /// 447, tentative number): from the fingerprint epoch 8 such a user runs with the group 0, as
    /// Docker runs it ([`hydo_image::EpochDefaults::oci_uid_root_group`], [`OciService::run_as`]).
    /// The build sets it when it unpacks the tree.
    pub nameless_uid: bool,
}

impl OciService {
    /// The user and group that `chpst -u` gets: `user`, or `<uid>:0` for a user id that the
    /// image does not name ([`OciService::nameless_uid`]) when `root_group` (the epoch's
    /// [`hydo_image::EpochDefaults::oci_uid_root_group`]). busybox's `chpst` gives such a user
    /// the group of its own number, Docker the group 0.
    fn run_as(&self, root_group: bool) -> String {
        if root_group && self.nameless_uid {
            format!("{}:0", self.user)
        } else {
            self.user.clone()
        }
    }
}

/// The parent process of an image service's program (Milestone 428), a busybox `hush` script
/// that runs as the service's user with the program's command line as its arguments: a
/// container's process 1. It ignores the signals a program sends its parent (gunicorn's
/// SIGUSR1 when it is ready, a worker's SIGUSR2), passes SIGTERM, SIGINT and SIGQUIT on to the
/// program (a graceful stop signals the service's main process alone), waits for it, and ends
/// as it ended: with its status, or by its signal. `hush`, not `sh`: busybox `sh` starts a job
/// with `&` with SIGINT and SIGQUIT ignored, and the program would inherit that.
pub const PARENT: &str =
    "trap 'kill -TERM $p 2>/dev/null' TERM; trap 'kill -INT $p 2>/dev/null' INT; \
trap 'kill -QUIT $p 2>/dev/null' QUIT; trap : HUP USR1 USR2 ALRM PIPE WINCH TSTP TTIN TTOU; \
\"$@\" & p=$!; while kill -0 $p 2>/dev/null; do wait $p; done; wait $p; c=$?; \
if [ $c -gt 128 ] && [ $c -lt 193 ]; then trap - $((c - 128)); kill -$((c - 128)) $$; fi; exit $c";

/// The parent of the program of a service with `pid_namespace: true` (Milestone 443, tentative
/// number): [`PARENT`], run as root by the launcher after `unshare -m -p`, so that it stays in the
/// guest's PID namespace (the process the agent started, which the faults signal) while its first
/// child is process 1 of the new one. That child mounts a `/proc` of the new namespace in the
/// service's own mount namespace and then becomes the program, with the user's `chpst` before it:
/// s6-overlay's `/init` refuses to run unless it is process 1. The parent forks nothing else, so
/// that no other process takes the number 1, and nothing after the program ended: a namespace
/// whose process 1 ended takes no new process.
pub const PIDNS_PARENT: &str =
    "trap 'kill -TERM $p 2>/dev/null' TERM; trap 'kill -INT $p 2>/dev/null' INT; \
trap 'kill -QUIT $p 2>/dev/null' QUIT; trap : HUP USR1 USR2 ALRM PIPE WINCH TSTP TTIN TTOU; \
( /.hydo/busybox mount -t proc proc /proc || exit 125; exec \"$@\" ) & p=$!; \
while kill -0 $p 2>/dev/null; do wait $p; done; wait $p; c=$?; \
if [ $c -gt 128 ] && [ $c -lt 193 ]; then trap - $((c - 128)); kill -$((c - 128)) $$; fi; exit $c";

/// Where the writable layer of an image service lives on the data disk (the guest path; on the
/// data partition `.hydo/layers/<service>`), and the file that says the copy is whole.
pub fn layer_dir(svc: &str) -> String {
    format!("/data/.hydo/layers/{svc}")
}

/// Where the writable layer of a `writable: overlay` service lives on the data disk (Milestone
/// 434): `upper` with the changes and `work`, the overlay file system's own directory.
pub fn upper_dir(svc: &str) -> String {
    format!("/data/.hydo/overlay/{svc}")
}

/// The room on the data disk for the changes of each `writable: overlay` service (Milestone
/// 434), besides `data.size_mib`: what a program writes into its root (configuration, logs,
/// caches), not its data, which belongs in a volume.
pub const UPPER_MIB: u64 = 256;

impl OciService {
    /// Whether the service's tree is its own: a `writable:` service neither shares a tree with
    /// `root.share_images` nor is shared, and a service with `drop:` shares only a tree with the
    /// same paths left out.
    pub fn own_tree(&self) -> bool {
        self.writable || self.overlay
    }

    /// The key of the tree that services may share: the image and the paths left out.
    pub fn tree_key(&self) -> String {
        if self.drop.is_empty() {
            self.img.config_digest.clone()
        } else {
            format!("{} drop {}", self.img.config_digest, self.drop.join(" "))
        }
    }
}

/// What `tls:` adds to every image service's root (src/tls.rs): the CA and the host names.
pub struct TlsTrust {
    pub ca_pem: String,
    pub host_lines: String,
}

#[derive(Clone)]
pub struct Mount {
    pub dst: String,
    pub src: Option<String>,
    pub tmpfs: bool,
    pub copy_up: bool,
    pub size: Option<String>,
    /// `owner:` (Milestone 495, tentative number): `user` in the manifest, which [`stage`]
    /// makes the service's `<uid>:<gid>` from the image's `/etc/passwd`, or `<uid>[:<gid>]`. An
    /// empty `src:` folder gets this owner at the mount, after `copy_up`.
    pub owner: Option<String>,
    /// Milestone 543 (tentative number): the mount `dst: "~"` of a home larger than
    /// [`HOME_COPY_MAX`], kept from the fingerprint epoch 10 because an overlay takes no copy
    /// ([`hydo_image::EpochDefaults::oci_tmpfs_overlay`]). Without overlayfs in the guest kernel
    /// the launcher leaves such a home read-only, as before, instead of copying it into RAM.
    pub overlay_only: bool,
}

impl Mount {
    /// The mount as text, for the key of a build's system part (`client::system_key`). A mount
    /// without `owner:` keeps the text of the builds before it.
    pub fn key_text(&self) -> String {
        let own = self
            .owner
            .as_ref()
            .map(|o| format!(" owner {o}"))
            .unwrap_or_default();
        format!(
            "{} {:?} {} {} {:?}{own}{}",
            self.dst,
            self.src,
            self.tmpfs,
            self.copy_up,
            self.size,
            if self.overlay_only {
                " overlay_only"
            } else {
                ""
            }
        )
    }
}

fn words(argv: &[Value]) -> String {
    argv.iter()
        .map(|a| shq(&py::str_of(a)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `_words(cfg.get(k) or [])` of an image config field (a string iterates as its characters).
fn words_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::Array(a)) => words(a),
        Some(Value::String(s)) => s
            .chars()
            .map(|c| shq(&c.to_string()))
            .collect::<Vec<_>>()
            .join(" "),
        _ => String::new(),
    }
}

fn expanduser(p: &str) -> String {
    if p == "~" || p.starts_with("~/") {
        if let Ok(h) = std::env::var("HOME") {
            return format!("{}{}", h.trim_end_matches('/'), &p[1..]);
        }
    }
    p.to_string()
}

fn image_path(v: &Value, arch: &str, mdir: &str, wh: &str) -> R<String> {
    let v = match v {
        Value::Object(o) => {
            let mut bad: Vec<String> = o
                .keys()
                .filter(|k| *k != "x86_64" && *k != "arm64")
                .cloned()
                .collect();
            bad.sort();
            if !bad.is_empty() {
                return Err(format!(
                    "{wh}: image: keys are architectures (x86_64, arm64), not {}",
                    bad.join(", ")
                ));
            }
            o.get(arch)
                .cloned()
                .ok_or_else(|| format!("{wh}: image: has no entry for {arch}"))?
        }
        other => other.clone(),
    };
    let s = match &v {
        Value::String(s) if !s.is_empty() => s.clone(),
        _ => {
            return Err(format!(
                "{wh}: image: a path to an OCI layout directory or a docker save tar (or a mapping x86_64: / arm64: of such paths)"
            ))
        }
    };
    let mut p = expanduser(&s);
    if !p.starts_with('/') {
        p = if mdir.ends_with('/') {
            format!("{mdir}{p}")
        } else {
            format!("{mdir}/{p}")
        };
    }
    if !Path::new(&p).exists() {
        // an imported project has the script that makes these files: name it first (0.3.4, two
        // readers ran `--check` before the fetch and were sent to docker save)
        let fetch = Path::new(mdir).join("fetch-images.sh");
        if fetch.is_file() {
            return Err(format!(
                "{wh}: image {p} does not exist yet. Run `sh {}` first: it fetches the images this project pins",
                fetch.display()
            ));
        }
        return Err(format!(
            "{wh}: image {p} does not exist. hydo-build does not pull images; produce the file with `docker save -o <file>.tar <image>` or `skopeo copy docker://<image>@sha256:<digest> oci:<dir>:<tag>` (MANIFEST.md)"
        ));
    }
    Ok(p)
}

/// The largest home that `dst: "~"` copies into RAM (Milestone 427): Mattermost's user has the
/// program's own folder `/mattermost` as its home, about 500 MiB, which a copy at every start
/// does not fit.
const HOME_COPY_MAX: u64 = 32 << 20;

/// Whether the files under `p` (symlinks not followed) hold more than `max` bytes.
fn bytes_over(p: &Path, max: u64) -> bool {
    fn walk(p: &Path, n: &mut u64, max: u64) -> bool {
        let Ok(md) = fs::symlink_metadata(p) else {
            return false;
        };
        if md.is_dir() {
            let Ok(rd) = fs::read_dir(p) else {
                return false;
            };
            for e in rd.flatten() {
                if walk(&e.path(), n, max) {
                    return true;
                }
            }
            false
        } else {
            *n += md.len();
            *n > max
        }
    }
    let mut n = 0;
    walk(p, &mut n, max)
}

/// Milestone 427: the mount `dst: "~"` goes on the user's home, before the mounts below it. It
/// goes away when the home is the root, a path no mount may take, on or below another mount, or
/// `big` (more than [`HOME_COPY_MAX`] in the image).
///
/// Milestone 543 (tentative number): with `overlay` (from the fingerprint epoch 10,
/// [`hydo_image::EpochDefaults::oci_tmpfs_overlay`]) a `big` home keeps its mount, marked
/// [`Mount::overlay_only`]: the launcher puts an overlay there, which copies nothing. Joplin
/// Server's home holds its `node_modules`; without a mount the home was read-only, and the
/// server stopped at its first `mkdir` there.
fn resolve_home(mounts: &mut Vec<Mount>, home: &str, big: bool, overlay: bool) {
    let Some(i) = mounts.iter().position(|m| m.dst == "~") else {
        return;
    };
    let mut mt = mounts.remove(i);
    mounts.retain(|m| m.dst != "~");
    if big && !overlay {
        return;
    }
    mt.overlay_only = big;
    let h = py::normpath(home);
    let under =
        |p: &str, d: &str| p == d || p.starts_with(&format!("{}/", d.trim_end_matches('/')));
    let bad = !mount_path_ok(&h)
        || format!("{h}/").contains("/../")
        || [
            "/", "/proc", "/sys", "/dev", "/tmp", "/data", "/.hydo", "/etc",
        ]
        .iter()
        .any(|d| under(&h, d) && (*d != "/" || h == "/"))
        || under_binds(&h)
        || mounts.iter().any(|m| under(&h, &m.dst));
    if bad {
        return;
    }
    mt.dst = h.clone();
    let at = mounts
        .iter()
        .position(|m| under(&m.dst, &h))
        .unwrap_or(mounts.len())
        .min(i);
    mounts.insert(at, mt);
}

fn mount_path_ok(p: &str) -> bool {
    let p = p.strip_suffix('\n').unwrap_or(p);
    p.starts_with('/')
        && p[1..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._@+=,:/-".contains(c))
}

/// `_mounts(v, where)`.
fn mounts_of(v: Option<Value>, wh: &str) -> Result<Vec<Mount>, Fail> {
    let m = |s: String| Fail::Manifest(s);
    let v = match v {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(a)) => a,
        Some(_) => return Err(m(format!("{wh}: mounts: must be a list"))),
    };
    let mut out = Vec::new();
    for (i, e) in v.iter().enumerate() {
        let w = format!("{wh}: mounts[{i}]");
        let Some(o) = e.as_object() else {
            return Err(m(format!(
                "{w}: must be a mapping {{src|tmpfs, dst, copy_up, owner, size}}"
            )));
        };
        let mut bad: Vec<&String> = o
            .keys()
            .filter(|k| !["src", "dst", "tmpfs", "copy_up", "owner", "size"].contains(&k.as_str()))
            .collect();
        bad.sort();
        if !bad.is_empty() {
            return Err(m(format!(
                "{w}: unknown field(s) {} (known: copy_up, dst, owner, size, src, tmpfs)",
                bad.iter()
                    .map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        }
        let dst = o.get("dst").cloned().unwrap_or(Value::Null);
        // A directory of the data disk may stand on /data (a Compose volume on /data, one per
        // service: the nodes of a cluster each with their own store); nothing else may.
        let data_dir_src = matches!(o.get("src"), Some(Value::String(s))
            if py::normpath(s).starts_with("/data/") && !format!("{s}/").contains("/../"));
        // Milestone 427: `dst: "~"` (a tmpfs only) is the home of the service's user, from the
        // image's /etc/passwd
        let home_dst = matches!(&dst, Value::String(d) if d == "~");
        let dst_ok = match &dst {
            Value::String(d) if d == "~" => o.get("tmpfs").is_some_and(py::truthy),
            Value::String(d) => {
                let nd = py::normpath(d);
                mount_path_ok(d)
                    && !format!("{d}/").contains("/../")
                    && !["/", "/proc", "/sys", "/dev", "/data", "/.hydo"].contains(&nd.as_str())
                    || nd == "/data" && mount_path_ok(d) && data_dir_src
            }
            _ => false,
        };
        if !dst_ok {
            return Err(m(format!(
                "{w}: dst {}: an absolute path other than / /proc /sys /dev /data (letters, digits and ._@+=,:/- only), or \"~\" (the user's home) for a tmpfs",
                py::repr(&dst)
            )));
        }
        let dst = dst.as_str().unwrap_or_default().to_string();
        let tm = o.get("tmpfs").is_some_and(py::truthy);
        let src = o.get("src").filter(|x| !x.is_null()).cloned();
        if tm == src.is_some() {
            return Err(m(format!(
                "{w}: give exactly one of src: (a guest path) and tmpfs: true"
            )));
        }
        if let Some(sv) = &src {
            let ok = matches!(sv, Value::String(x) if mount_path_ok(x) && !format!("{x}/").contains("/../"));
            if !ok {
                return Err(m(format!(
                    "{w}: src {}: an absolute guest path (letters, digits and ._@+=,:/- only)",
                    py::repr(sv)
                )));
            }
        }
        let size = o.get("size").filter(|x| !x.is_null()).cloned();
        if let Some(sz) = &size {
            let t = py::str_of(sz);
            let digits = t.trim_end_matches(['k', 'm', 'g']);
            let ok = tm
                && !digits.is_empty()
                && digits.chars().all(|c| c.is_ascii_digit())
                && t.len() - digits.len() <= 1;
            if !ok {
                return Err(m(format!("{w}: size: only with tmpfs: true, e.g. 64m")));
            }
        }
        let copy_up = o.get("copy_up").is_some_and(py::truthy);
        // Milestone 503 (tentative number): copy_up on dst /data (a folder of the data disk, as
        // the check above asks) fills it from the image's own /data once ([`mount_body_of`])
        // Milestone 495 (tentative number): `owner: user` or `<uid>[:<gid>]`, on a `src:` folder
        let owner = match o.get("owner").filter(|x| !x.is_null()) {
            None => None,
            Some(ov) => {
                let t = py::str_of(ov);
                let num = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
                let parts: Vec<&str> = t.split(':').collect();
                let ok = t == "user" || (parts.len() <= 2 && parts.iter().all(|p| num(p)));
                if !ok {
                    return Err(m(format!(
                        "{w}: owner {}: `user` (the service's user) or `<uid>[:<gid>]` in numbers",
                        py::repr(ov)
                    )));
                }
                if tm {
                    return Err(m(format!(
                        "{w}: owner: only on a src: folder (a tmpfs takes the image folder's owner with copy_up)"
                    )));
                }
                Some(t)
            }
        };
        out.push(Mount {
            dst: if home_dst { dst } else { py::normpath(&dst) },
            src: src.map(|x| py::str_of(&x)),
            tmpfs: tm,
            copy_up,
            size: size.map(|x| py::str_of(&x)),
            owner,
            overlay_only: false,
        });
    }
    Ok(out)
}

/// `prepare(m, manifest_path, arch)`: for every service with image:, read the image's config,
/// compute the effective command, env, workdir and user, point the service's cmd at the
/// generated launcher and drop the image keys from the service.
pub fn prepare(
    m: &mut Value,
    manifest_path: &str,
    arch: &str,
    io: &mut Io,
) -> Result<Vec<OciService>, Fail> {
    let any = m
        .get("services")
        .and_then(Value::as_array)
        .is_some_and(|a| {
            a.iter()
                .any(|s| s.as_object().is_some_and(|o| o.contains_key("image")))
        });
    if !any {
        return Ok(Vec::new());
    }
    let mdir = py::dirname(&py::abspath(manifest_path));
    // Milestone 431: the guest's keys that decide every image service's tree and helper
    let guest_key = |k: &str| {
        m.get("guest")
            .and_then(|g| g.get(k))
            .and_then(Value::as_bool)
    };
    let (resolv_conf, ready_as_user) = (guest_key("resolv_conf"), guest_key("ready_as_user"));
    // Milestone 512 (tentative number): the variable HOSTNAME
    let hostname_env = guest_key("hostname_env");
    // Milestone 482 (tentative number): the guest's own host name in each tree's /etc/hosts
    let own_name = crate::shell::own_name_line(m, arch);
    let uts = crate::shell::service_hostnames_on(m);
    let mut out = Vec::new();
    let n = m["services"].as_array().map(|a| a.len()).unwrap_or(0);
    for i in 0..n {
        let s = m["services"][i]
            .as_object_mut()
            .ok_or_else(|| Fail::Crash(format!("services[{i}] is not a mapping")))?;
        let wh = format!(
            "services[{}] ({})",
            i,
            py::str_of(s.get("name").unwrap_or(&Value::Null))
        );
        if !s.contains_key("image") {
            let extra: Vec<&str> = OCI_KEYS
                .iter()
                .copied()
                .filter(|k| s.contains_key(*k))
                .collect();
            if !extra.is_empty() {
                return Err(Fail::Manifest(format!(
                    "{wh}: {} only with image:",
                    extra.join(", ")
                )));
            }
            continue;
        }
        // Milestone 392: the keys a version of the service inherits, before `one` removes them
        let raw = s.clone();
        let name = py::str_of(s.get("name").unwrap_or(&Value::Null));
        let mut base = one(s, &name, &wh, &mdir, arch, io)?;
        let nv = s
            .get("versions")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        base.versioned = nv > 0;
        out.push(base);
        for j in 0..nv {
            let v = s["versions"][j]
                .as_object_mut()
                .ok_or_else(|| Fail::Crash(format!("{wh}: versions[{j}] is not a mapping")))?;
            let vname = py::str_of(v.get("name").unwrap_or(&Value::Null));
            let key = version_key(&name, &vname);
            let mut t = Map::new();
            t.insert("name".into(), Value::String(key.clone()));
            for k in VERSION_INHERITS {
                if let Some(x) = raw.get(*k) {
                    t.insert((*k).into(), x.clone());
                }
            }
            for k in ["image", "image_ref", "entrypoint", "cmd"] {
                if let Some(x) = v.shift_remove(k) {
                    t.insert(k.into(), x);
                }
            }
            // the version's env: over the service's
            if let Some(Value::Object(e)) = v.shift_remove("env") {
                let mut m2 = match t.shift_remove("env") {
                    Some(Value::Object(o)) => o,
                    _ => Map::new(),
                };
                for (k, x) in e {
                    m2.insert(k, x);
                }
                t.insert("env".into(), Value::Object(m2));
            }
            let mut o = one(
                &mut t,
                &key,
                &format!("{wh}.versions[{j}]"),
                &mdir,
                arch,
                io,
            )?;
            o.service = name.clone();
            o.version = Some(vname);
            o.versioned = true;
            v.insert("cmd".into(), t.get("cmd").cloned().unwrap_or(Value::Null));
            out.push(o);
        }
    }
    for o in out.iter_mut() {
        o.resolv_conf = resolv_conf;
        o.ready_as_user = ready_as_user;
        o.hostname_env = hostname_env;
        o.own_name = own_name.clone();
        o.uts = uts;
    }
    Ok(out)
}

/// The keys of an image service that each of its versions inherits (Milestone 392); a version's
/// own `image:`, `image_ref:`, `entrypoint:`, `cmd:` and `env:` come over them.
const VERSION_INHERITS: &[&str] = &[
    "entrypoint",
    "cmd",
    "env",
    "env_file",
    "workdir",
    "user",
    "mounts",
    "own_parent",
    "pid_namespace",
];

/// The tree key of a version of an image service (Milestone 392): its root is `/oci/<key>` and
/// its launcher `/etc/hydo/oci/<key>/run`. A service's name has no `@`, so no key meets another
/// service's.
pub fn version_key(svc: &str, version: &str) -> String {
    format!("{svc}@{version}")
}

/// One image service of [`prepare`]: `s` is the service's mapping (or, for a version of it,
/// the mapping that [`prepare`] makes of the service's keys and the version's), `name` its tree
/// key. The image keys are removed from `s`, and its cmd becomes the launcher.
fn one(
    s: &mut Map<String, Value>,
    name: &str,
    wh: &str,
    mdir: &str,
    arch: &str,
    io: &mut Io,
) -> Result<OciService, Fail> {
    let img_v = s.shift_remove("image").unwrap_or(Value::Null);
    let path = image_path(&img_v, arch, mdir, wh).map_err(Fail::Manifest)?;
    let rf = s.shift_remove("image_ref");
    let rf = match rf {
        None | Some(Value::Null) => None,
        Some(x) => Some(py::str_of(&x)),
    };
    let img = Image::new(&path, rf.as_deref(), arch).map_err(Fail::Manifest)?;
    let cfg = img.config_section();
    let (entry, dflt_cmd) = if s.contains_key("entrypoint") {
        let v = s.shift_remove("entrypoint").unwrap_or(Value::Null);
        let e = match &v {
            Value::Array(a) => words(a),
            Value::Null => String::new(),
            other => py::str_of(other),
        };
        (e, String::new())
    } else {
        (
            words_of(sget(&cfg, "Entrypoint")),
            words_of(sget(&cfg, "Cmd")),
        )
    };
    let cmd = match s.get("cmd") {
        Some(Value::Array(a)) => words(a),
        Some(v) => py::str_of(v),
        None => dflt_cmd,
    };
    let final_cmd = py::strip(&format!("{entry} {cmd}")).to_string();
    if final_cmd.is_empty() {
        return Err(Fail::Manifest(format!(
            "{wh}: the image has no Entrypoint/Cmd; give cmd:"
        )));
    }
    let mut env: Vec<(String, String)> = Vec::new();
    let mut keys: HashMap<String, usize> = HashMap::new();
    if let Some(Value::Array(a)) = sget(&cfg, "Env") {
        for kvs in a {
            let t = kvs.as_str().ok_or_else(|| {
                Fail::Crash(format!(
                    "{path}: the image config's Env has a non-string entry"
                ))
            })?;
            let (k, v) = t.split_once('=').unwrap_or((t, ""));
            keys.insert(k.to_string(), env.len());
            env.push((k.to_string(), v.to_string()));
        }
    }
    // env_file: (a format-1 addition, M243): its values before env:, which wins
    if let Some(f) = s.shift_remove("env_file") {
        let fp = hydo_manifest::oci::env_file_path(&py::str_of(&f), mdir);
        for (k, v) in hydo_manifest::oci::read_env_file(&fp)
            .map_err(|e| Fail::Manifest(format!("{wh}: {e}")))?
        {
            if let Some(&j) = keys.get(&k) {
                env[j].1 = v;
            } else {
                keys.insert(k.clone(), env.len());
                env.push((k, v));
            }
        }
    }
    let menv = s.shift_remove("env").filter(py::truthy);
    match menv {
        None => {}
        Some(Value::Object(o)) => {
            for (k, v) in o {
                if !crate::fullmatch_ident(&k) {
                    return Err(Fail::Manifest(format!(
                        "{wh}: env: {} is not a valid variable name",
                        py::repr_str(&k)
                    )));
                }
                let v = match v {
                    Value::Null => String::new(),
                    Value::Bool(b) => if b { "true" } else { "false" }.to_string(),
                    other => py::str_of(&other),
                };
                if let Some(&j) = keys.get(&k) {
                    env[j].1 = v;
                } else {
                    keys.insert(k.clone(), env.len());
                    env.push((k, v));
                }
            }
        }
        Some(_) => return Err(Fail::Manifest(format!("{wh}: env: must be a mapping"))),
    }
    if !keys.contains_key("PATH") {
        env.insert(0, ("PATH".into(), DEFAULT_PATH.into()));
    }
    let wd = s.shift_remove("workdir").filter(py::truthy);
    let workdir = match wd {
        Some(v) => py::str_of(&v),
        None => sget(&cfg, "WorkingDir")
            .filter(|x| py::truthy(x))
            .map(py::str_of)
            .unwrap_or_else(|| "/".into()),
    };
    if !workdir.starts_with('/') {
        return Err(Fail::Manifest(format!(
            "{wh}: workdir {} must be absolute",
            py::repr_str(&workdir)
        )));
    }
    let user = match s.shift_remove("user") {
        None | Some(Value::Null) => sget(&cfg, "User")
            .filter(|x| py::truthy(x))
            .map(py::str_of)
            .unwrap_or_default(),
        Some(u) => py::str_of(&u),
    };
    let user = if ["root", "0", "0:0", "root:root"].contains(&user.as_str()) {
        String::new()
    } else {
        user
    };
    let mounts = mounts_of(s.shift_remove("mounts"), wh)?;
    let own_parent = match s.shift_remove("own_parent") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(b),
        Some(_) => return Err(Fail::Manifest(format!("{wh}: own_parent: true or false"))),
    };
    let pid_namespace = match s.shift_remove("pid_namespace") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => b,
        Some(_) => {
            return Err(Fail::Manifest(format!(
                "{wh}: pid_namespace: true or false"
            )))
        }
    };
    let (writable, overlay) = match s.shift_remove("writable") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => (false, false),
        Some(Value::Bool(true)) => (true, false),
        Some(Value::String(o)) if o == "overlay" => (false, true),
        Some(_) => {
            return Err(Fail::Manifest(format!(
                "{wh}: writable: true, false or overlay"
            )))
        }
    };
    let drop = match s.shift_remove("drop") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => {
            let mut v = Vec::new();
            for x in a {
                match x.as_str().map(|p| p.trim_matches('/')) {
                    Some(p) if !p.is_empty() => v.push(p.to_string()),
                    _ => {
                        return Err(Fail::Manifest(format!(
                            "{wh}: drop: a list of absolute paths in the image"
                        )))
                    }
                }
            }
            v
        }
        Some(_) => {
            return Err(Fail::Manifest(format!(
                "{wh}: drop: a list of absolute paths in the image"
            )))
        }
    };
    s.insert(
        "cmd".into(),
        Value::String(format!("/etc/hydo/oci/{name}/run")),
    );
    let tags = if img.ref_names.is_empty() {
        "untagged".to_string()
    } else {
        img.ref_names.join(",")
    };
    let man = img
        .manifest_digest
        .as_ref()
        .map(|d| format!(", manifest {}", head(d, 19)))
        .unwrap_or_default();
    errln(
        io,
        &format!(
            "hydo-build: service {name} from image {path} ({tags}, config {}{man})",
            head(&img.config_digest, 19)
        ),
    );
    Ok(OciService {
        svc: name.to_string(),
        service: name.to_string(),
        version: None,
        versioned: false,
        path,
        img,
        final_cmd,
        env,
        workdir,
        user,
        mounts,
        writable,
        overlay,
        drop,
        own_parent,
        pid_namespace,
        resolv_conf: None,
        ready_as_user: None,
        hostname_env: None,
        own_name: None,
        uts: false,
        nameless_uid: false,
    })
}

fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn under_binds(dst: &str) -> bool {
    let first = dst.trim_start_matches('/').split('/').next().unwrap_or("");
    BINDS.contains(&first)
}

/// `_mount_lines(o)`: the launcher head's mounts, once per boot, under a flock (the launcher of an
/// image built before the fingerprint epoch 5; [`once_lines`] from epoch 5).
fn mount_lines(o: &OciService) -> String {
    mount_lines_of(&o.svc, &o.mounts)
}

fn mount_lines_of(svc: &str, mounts: &[Mount]) -> String {
    let mut l = lock_open(svc);
    l.extend(fd_links());
    l.extend(mount_body(svc, mounts, false, false));
    l.extend(lock_close(svc));
    l.join("\n") + "\n"
}

/// The start of the block that runs once per boot, under the service's lock: the done file is
/// tested again under the lock, because another start may have finished it while this one waited.
fn lock_open(svc: &str) -> Vec<String> {
    vec![
        format!("if [ ! -f /tmp/hydo/oci-mnt.{svc}.done ]; then"),
        format!("  $BB mkdir -p /tmp/hydo; exec 9> /tmp/hydo/oci-mnt.{svc}.lock; $BB flock 9"),
        "  hmnt() { $BB grep -q \" $1 \" /proc/mounts; }".to_string(),
        format!("  if [ ! -f /tmp/hydo/oci-mnt.{svc}.done ]; then"),
    ]
}

/// The end of [`lock_open`]'s block: the done file, then the lock released.
fn lock_close(svc: &str) -> Vec<String> {
    vec![
        format!("    : > /tmp/hydo/oci-mnt.{svc}.done"),
        "  fi".into(),
        "  exec 9>&-".into(),
        "fi".into(),
    ]
}

/// `/dev/fd`, `/dev/stdin`, `/dev/stdout` and `/dev/stderr` where devtmpfs lacks them.
fn fd_links() -> Vec<String> {
    vec![
        "    for l in fd:/proc/self/fd stdin:/proc/self/fd/0 stdout:/proc/self/fd/1 stderr:/proc/self/fd/2; do".to_string(),
        "      [ -e /dev/${l%%:*} ] || $BB ln -s ${l#*:} /dev/${l%%:*}".to_string(),
        "    done".to_string(),
    ]
}

/// The service's own `mounts:`, in their order, each unless `/proc/mounts` has it already.
fn mount_body(svc: &str, mounts: &[Mount], fill_once: bool, overlay: bool) -> Vec<String> {
    mount_body_of(svc, mounts.iter().enumerate(), fill_once, overlay)
}

/// The mark beside the folder `src` that says a mount with `copy_up` filled it
/// ([`hydo_image::EpochDefaults::oci_copy_up_once`]): `/data/vol/.pgdata.hydo-filled` for
/// `/data/vol/pgdata`. It is on the folder's own file system, so it lasts as long as the folder.
fn filled_mark(src: &str) -> String {
    let n = py::normpath(src);
    let (dir, name) = n.rsplit_once('/').unwrap_or(("", n.as_str()));
    format!("{dir}/.{name}.hydo-filled")
}

/// Milestone 543 (tentative number, from the fingerprint epoch 10,
/// [`hydo_image::EpochDefaults::oci_tmpfs_overlay`]): the lines of a tmpfs with `copy_up` at
/// `d` (`$R` and the mount's `dst`). When the guest kernel has overlayfs (built in, or the
/// image's `/lib/modules/overlay.ko`), the folder becomes an overlay: the image's folder is its
/// read-only lower layer, and the changes go to the tmpfs, as Docker's writable layer keeps
/// them. A file the service never changes costs no RAM, and the tmpfs's size limit (half the
/// guest's RAM, or `size:`) counts the changes only. Before, the launcher copied the whole folder
/// into the tmpfs and dropped the copy's errors: Joplin Server's home, with its `node_modules`,
/// did not fit, and the server stopped at `mkdir` with ENOENT. The upper layer takes the
/// folder's owner and mode, which the overlay's root shows. The options are those of
/// `writable: overlay` (Milestone 434). Without overlayfs the folder is copied as before, and a
/// full tmpfs stops the start with a message that names the folder and what to change.
fn tmpfs_lines(svc: &str, k: usize, mt: &Mount, d: &str) -> Vec<String> {
    let t = format!("/tmp/hydo/oci-tmpfs/{svc}/{k}");
    let opt = mt
        .size
        .as_ref()
        .map(|s| format!("-o size={s} "))
        .unwrap_or_default();
    let full = format!(
        "hydo-oci: the image's files at {} do not fit the service's tmpfs there (copy_up without overlayfs in the guest kernel; a tmpfs holds at most half the guest's RAM unless its size: says more): give the mount a size: or raise guest.ram_mib",
        mt.dst
    );
    let mut l = vec![
        format!("    if ! hmnt {d}; then"),
        format!("      $BB mkdir -p {t} && $BB mount -t tmpfs {opt}none {t} || exit 125"),
        format!("      if [ -d {d} ] && {{ $BB grep -qw overlay /proc/filesystems || $BB insmod /lib/modules/overlay.ko 2>/dev/null; $BB grep -qw overlay /proc/filesystems; }}; then"),
        format!("        $BB mkdir -p {t}/upper {t}/work && $BB chown $($BB stat -c %u:%g {d}) {t}/upper && $BB chmod $($BB stat -c %a {d}) {t}/upper || exit 125"),
        format!("        $BB mount -t overlay overlay -o lowerdir={d},upperdir={t}/upper,workdir={t}/work,index=off,xino=off,redirect_dir=off,metacopy=off {d} || exit 125"),
        "      else".into(),
    ];
    if mt.overlay_only {
        // a home too large to copy stays read-only without overlayfs, as before epoch 10
        let ro = format!(
            "hydo-oci: {} stays read-only: the image holds more there than the launcher copies into RAM, and the guest kernel has no overlayfs",
            mt.dst
        );
        l.push(format!("        echo {} >&2", shq(&ro)));
    } else {
        l.push(format!("        if [ -d {d} ]; then E=$($BB cp -a {d}/. {t}/ 2>&1) || case \"$E\" in *'No space'*) echo {} >&2; exit 125;; esac; $BB chown $($BB stat -c %u:%g {d}) {t} && $BB chmod $($BB stat -c %a {d}) {t}; fi", shq(&full)));
        l.push(format!("        $BB mount --bind {t} {d} || exit 125"));
    }
    l.push("      fi".into());
    l.push("    fi".into());
    l
}

/// Whether an image service of the image has a tmpfs with `copy_up` (Milestone 547, tentative
/// number): its launcher puts an overlay there from the fingerprint epoch 10 ([`tmpfs_lines`]),
/// so from the epoch 11 ([`hydo_image::EpochDefaults::oci_overlayfs`]) the image gets overlayfs on
/// every engine: hvx's x86_64 image carries the module, and the Mac and KVM engines boot their
/// kernels for containers. It reads the mounts as [`prepare`] leaves them, before [`stage`] drops
/// a home that no mount may take.
pub fn copy_up_tmpfs(oci: &[OciService]) -> bool {
    oci.iter()
        .any(|o| o.mounts.iter().any(|mt| mt.tmpfs && mt.copy_up))
}

/// Whether a mount goes on the service's `/tmp` (Milestone 431).
fn on_tmp(mt: &Mount) -> bool {
    py::normpath(&mt.dst) == "/tmp"
}

/// [`mount_body`] of some of the mounts, each with its index in `mounts:` (which names its
/// tmpfs). `fill_once` (from the fingerprint epoch 8, Milestone 447, tentative number,
/// [`hydo_image::EpochDefaults::oci_copy_up_once`]): a `src:` folder with `copy_up` is filled
/// from the image only by the first mount that finds the image's folder, of any service at any
/// boot, as Docker fills a named volume once, when it creates the container: that mount copies
/// the files, owner and mode when the folder is empty, and leaves [`filled_mark`] beside it either
/// way. Before, every first mount of a boot that found the folder empty filled it again (open item
/// 238).
///
/// `overlay` (from the fingerprint epoch 10, Milestone 543, tentative number,
/// [`hydo_image::EpochDefaults::oci_tmpfs_overlay`]): a tmpfs with `copy_up` is an overlay on the
/// image's folder, its changes in the tmpfs, when the guest kernel has overlayfs ([`tmpfs_lines`]).
fn mount_body_of<'a>(
    svc: &str,
    mounts: impl Iterator<Item = (usize, &'a Mount)>,
    fill_once: bool,
    overlay: bool,
) -> Vec<String> {
    let mut l = Vec::new();
    for (k, mt) in mounts {
        let d = format!("$R{}", mt.dst);
        if under_binds(&mt.dst) {
            l.push(format!("    [ -e {d} ] || $BB mkdir -p {d}"));
        }
        if mt.tmpfs && mt.copy_up && overlay {
            l.extend(tmpfs_lines(svc, k, mt, &d));
        } else if mt.tmpfs {
            let t = format!("/tmp/hydo/oci-tmpfs/{svc}/{k}");
            let opt = mt
                .size
                .as_ref()
                .map(|s| format!("-o size={s} "))
                .unwrap_or_default();
            l.push(format!("    if ! hmnt {d}; then"));
            l.push(format!(
                "      $BB mkdir -p {t} && $BB mount -t tmpfs {opt}none {t} || exit 125"
            ));
            if mt.copy_up {
                l.push(format!(
                    "      [ -d {d} ] && $BB cp -a {d}/. {t}/ 2>/dev/null"
                ));
                l.push(format!(
                    "      [ -d {d} ] && $BB chown $($BB stat -c %u:%g {d}) {t} && $BB chmod $($BB stat -c %a {d}) {t}"
                ));
            } else {
                l.push(format!("      $BB chmod 1777 {t}"));
            }
            l.push(format!("      $BB mount --bind {t} {d} || exit 125"));
            l.push("    fi".into());
        } else if mt.dst == "/data" {
            // a data-disk directory over the data disk's own bind (made by the head above, so
            // `hmnt` would always say yes): once per boot, guarded by the done file
            let s = mt.src.clone().unwrap_or_default();
            // Milestone 503 (tentative number): with copy_up, the image's own /data, which the
            // head's bind of the data disk hides, when it holds files (an image that keeps its
            // program in its working folder /data, as Docker's writable layer has it): a bind of
            // the service's root without the mounts on it shows it, and its /data is bound back
            // in place (writable when the root is, `writable: overlay`). An empty one takes the
            // data disk's folder, as without copy_up. No copy: such a /data may hold gigabytes.
            let v = format!("/tmp/hydo/oci-img/{svc}");
            let mut tail = Vec::new();
            if let Some(ow) = &mt.owner {
                tail.push(format!("    $BB mkdir -p {s}"));
                tail.push(format!(
                    "    [ -n \"$($BB ls -A {s})\" ] || $BB chown {ow} {s}"
                ));
            }
            tail.push(format!(
                "    $BB mkdir -p {s} && $BB mount --bind {s} {d} || exit 125"
            ));
            if mt.copy_up {
                l.push(format!("    $BB mkdir -p {v}"));
                l.push(format!(
                    "    if $BB mount --bind $R {v} && [ -n \"$($BB ls -A {v}/data 2>/dev/null)\" ]; then"
                ));
                l.push(format!("      $BB mount --bind {v}/data {d} || exit 125"));
                l.push(format!("      $BB umount {v}"));
                l.push("    else".into());
                l.push(format!("      $BB umount {v} 2>/dev/null"));
                l.extend(tail.into_iter().map(|x| format!("  {x}")));
                l.push("    fi".into());
            } else {
                l.extend(tail);
            }
        } else {
            let s = mt.src.clone().unwrap_or_default();
            l.push(format!("    if ! hmnt {d}; then"));
            if mt.copy_up && fill_once {
                let f = filled_mark(&s);
                l.push(format!("      $BB mkdir -p {s}"));
                l.push(format!(
                    "      if [ ! -e {f} ] && [ -d {d} ]; then if [ -z \"$($BB ls -A {s})\" ]; then $BB cp -a {d}/. {s}/ 2>/dev/null; $BB chown $($BB stat -c %u:%g {d}) {s}; $BB chmod $($BB stat -c %a {d}) {s}; fi; : > {f}; fi"
                ));
            } else if mt.copy_up {
                l.push(format!("      $BB mkdir -p {s}"));
                l.push(format!(
                    "      if [ -d {d} ] && [ -z \"$($BB ls -A {s})\" ]; then $BB cp -a {d}/. {s}/ 2>/dev/null; $BB chown $($BB stat -c %u:%g {d}) {s}; $BB chmod $($BB stat -c %a {d}) {s}; fi"
                ));
            }
            // Milestone 495 (tentative number): `owner:` gives a folder that is still empty to
            // the service's user, as a person's `chown` of a bind folder does before
            // `docker compose up`
            if let Some(ow) = &mt.owner {
                if !mt.copy_up {
                    l.push(format!("      $BB mkdir -p {s}"));
                }
                l.push(format!(
                    "      [ -n \"$($BB ls -A {s})\" ] || $BB chown {ow} {s}"
                ));
            }
            l.push(format!("      $BB mount --bind {s} {d} || exit 125"));
            l.push("    fi".into());
        }
    }
    l
}

/// The launcher's mounts from the fingerprint epoch 5 (Milestone 317,
/// [`hydo_image::EpochDefaults::oci_mounts_once`]): one block per boot under the service's lock,
/// the same block in the launcher and in every `hydo-oci` helper. It binds the shared tree
/// (`root.share_images`, the owner's tree), then `/proc`, `/sys`, `/dev`, `/tmp` and `/data`,
/// then the service's `mounts:`, and `/proc/mounts` decides each. Before epoch 5 the launcher and
/// each helper bound the shared tree and the system folders outside the lock on every start,
/// when busybox's `mountpoint` said no. A readiness check that started with the launcher could
/// then look at `$R/dev` before the launcher bound it, and bind it after the launcher had mounted
/// the service's tmpfs on `$R/dev/shm`: a second `/dev` over the first hid the tmpfs, and
/// PostgreSQL found devtmpfs's `/dev/shm` (open item 162).
///
/// `own_tmp` (from the fingerprint epoch 5, Milestone 331,
/// [`hydo_image::EpochDefaults::oci_own_tmp`]): the service's `/tmp` is the guest's folder
/// [`own_tmp_dir`], not the guest's `/tmp`, as a container's `/tmp` is its own. The guest's
/// `/tmp/hydo` is bound at its `/tmp/hydo` (`$HYDO_ACKED`, `$HYDO_LOG` and the other run files),
/// and the guest's `/tmp` at `/.hydo/tmp` ([`GUEST_TMP`], where `$HYDO_BUGGIFY_FILE` points).
///
/// `sys_rbind` (from the fingerprint epoch 5, Milestone 338,
/// [`hydo_image::EpochDefaults::oci_sys_rbind`]): `/sys` is bound recursively, with the mounts
/// under it, so the service finds the cgroup2 files under `/sys/fs/cgroup` that the host
/// controller mounted at boot (Milestone 283). A plain bind showed the empty folder (open item
/// 144).
///
/// `fill_once` (from the fingerprint epoch 8) and `overlay` (from the epoch 10): see
/// [`mount_body_of`].
///
/// `tmp_copy` (from the fingerprint epoch 10, Milestone 543, tentative number,
/// [`hydo_image::EpochDefaults::oci_tmp_copy_up`]): the service's own `/tmp` starts with the
/// files of the image's `/tmp`, copied with their owners and modes when the guest's folder is
/// made, as a container's writable layer shows them. Before, the empty folder hid them
/// (Flagsmith's `/tmp/prometheus`).
#[allow(clippy::too_many_arguments)]
fn once_lines(
    svc: &str,
    tmp_svc: &str,
    shares: Option<&str>,
    mounts: &[Mount],
    own_tmp: bool,
    sys_rbind: bool,
    fill_once: bool,
    tmp_copy: bool,
    overlay: bool,
) -> String {
    let mut l = lock_open(svc);
    let bind = |d: &str| {
        let how = if sys_rbind && d == "sys" {
            "--rbind"
        } else {
            "--bind"
        };
        format!("    hmnt $R/{d} || $BB mount {how} /{d} $R/{d} || exit 125")
    };
    if let Some(owner) = shares {
        // the shared tree first, then the binds and mounts on this service's own mount of it
        l.push(format!(
            "    hmnt $R || $BB mount --bind /oci/{owner} $R || exit 125"
        ));
    }
    if own_tmp {
        // a version's root has its service's /tmp (Milestone 392), as a restart keeps it
        let own = own_tmp_dir(tmp_svc);
        if sys_rbind {
            l.extend(["proc", "sys", "dev"].map(bind));
        } else {
            l.push(
                "    for d in proc sys dev; do hmnt $R/$d || $BB mount --bind /$d $R/$d || exit 125; done"
                    .into(),
            );
        }
        // Milestone 431: a mount of `mounts:` on /tmp (a tmpfs or a volume) takes the place of
        // the guest's folder; the run files and the guest's /tmp are bound on it as on the folder
        match mounts.iter().enumerate().find(|(_, m)| on_tmp(m)) {
            Some(t) => l.extend(mount_body_of(svc, std::iter::once(t), fill_once, overlay)),
            None if tmp_copy => l.push(format!(
                "    hmnt $R/tmp || {{ {{ [ -d {own} ] || {{ $BB mkdir -p {own} && {{ $BB cp -a $R/tmp/. {own}/ 2>/dev/null; :; }}; }}; }} && $BB chmod 1777 {own} && $BB mount --bind {own} $R/tmp; }} || exit 125"
            )),
            None => l.push(format!(
                "    hmnt $R/tmp || {{ $BB mkdir -p {own} && $BB chmod 1777 {own} && $BB mount --bind {own} $R/tmp; }} || exit 125"
            )),
        }
        l.push(
            "    hmnt $R/tmp/hydo || { $BB mkdir -p /tmp/hydo $R/tmp/hydo && $BB mount --bind /tmp/hydo $R/tmp/hydo; } || exit 125"
                .into(),
        );
        l.push(format!(
            "    hmnt $R/{GUEST_TMP} || $BB mount --bind /tmp $R/{GUEST_TMP} || exit 125"
        ));
        l.push("    hmnt $R/data || $BB mount --bind /data $R/data || exit 125".into());
    } else if sys_rbind {
        l.extend(BINDS.iter().map(|d| bind(d)));
    } else {
        l.push(format!(
            "    for d in {}; do hmnt $R/$d || $BB mount --bind /$d $R/$d || exit 125; done",
            BINDS.join(" ")
        ));
    }
    if !mounts.is_empty() {
        l.extend(fd_links());
        if own_tmp {
            l.extend(mount_body_of(
                svc,
                mounts.iter().enumerate().filter(|(_, m)| !on_tmp(m)),
                fill_once,
                overlay,
            ));
        } else {
            l.extend(mount_body(svc, mounts, fill_once, overlay));
        }
    }
    l.extend(lock_close(svc));
    l.join("\n") + "\n"
}

/// `writable: true`: bind the service's layer over its root, once per boot, under a lock (the
/// launcher and `hydo-oci` may start together). An x86_64 image carries the layer on its data
/// partition already (hydo-build put the image's tree there); an arm64 image copies its root
/// (in the initramfs) to the data disk at the first start and syncs it before saying so.
fn layer_lines(svc: &str) -> String {
    let l = layer_dir(svc);
    [
        "if ! $BB mountpoint -q $R; then".to_string(),
        format!("  $BB mkdir -p /tmp/hydo; exec 8> /tmp/hydo/oci-layer.{svc}.lock; $BB flock 8"),
        "  if ! $BB mountpoint -q $R; then".to_string(),
        format!("    L={l}"),
        "    if [ ! -f $L.done ]; then { $BB rm -rf $L && $BB mkdir -p $L && $BB cp -a $R/. $L/ && $BB sync && : > $L.done && $BB sync; } || exit 125; fi".to_string(),
        "    $BB mount --bind $L $R || exit 125".to_string(),
        "  fi".to_string(),
        "  exec 8>&-".to_string(),
        "fi".to_string(),
    ]
    .join("\n")
        + "\n"
}

/// `writable: overlay` (Milestone 434): mount an overlay file system on the service's root,
/// once per boot, under a lock: the tree in the root is its read-only lower layer, and the
/// changes go to the upper layer on the data disk ([`upper_dir`]), which a restart and a power
/// cut keep as far as it was flushed. hvx's kernel has overlayfs as a module, which the image
/// carries (`/lib/modules/overlay.ko`); the Mac and KVM kernels for containers have it built in.
/// The options are fixed, so that every kernel behaves the same: no index, no inode numbers
/// across layers, no redirected directories and no copy of the metadata alone, as Docker's
/// layers on a kernel with overlayfs' defaults.
fn overlay_lines(svc: &str) -> String {
    let u = upper_dir(svc);
    [
        "if ! $BB mountpoint -q $R; then".to_string(),
        format!("  $BB mkdir -p /tmp/hydo; exec 8> /tmp/hydo/oci-layer.{svc}.lock; $BB flock 8"),
        "  if ! $BB mountpoint -q $R; then".to_string(),
        format!("    U={u}"),
        "    $BB grep -qw overlay /proc/filesystems || $BB insmod /lib/modules/overlay.ko 2>/dev/null".to_string(),
        "    $BB mkdir -p $U/upper $U/work || exit 125".to_string(),
        "    $BB mount -t overlay overlay -o lowerdir=$R,upperdir=$U/upper,workdir=$U/work,index=off,xino=off,redirect_dir=off,metacopy=off $R || { echo \"hydo-oci: cannot mount the overlay root of the service (writable: overlay needs overlayfs in the guest kernel)\" >&2; exit 125; }".to_string(),
        "  fi".to_string(),
        "  exec 8>&-".to_string(),
        "fi".to_string(),
    ]
    .join("\n")
        + "\n"
}

/// The launcher's last lines for a service with `pid_namespace: true` (Milestone 443, tentative
/// number), as Docker starts a container: a check that the guest kernel has PID namespaces (the
/// Mac and KVM kernels for containers and hvx's kernel), then `unshare -m -p` before the `chroot`,
/// and [`PIDNS_PARENT`] as root with the user's `chpst` and the program as its arguments. The
/// mount namespace keeps the new `/proc` from the guest and the other services; it is a slave of
/// the guest's, so a mount that the guest makes later reaches it.
fn pidns_tail(chroot: &str, workdir: &str, user: &str, cmd: &str) -> String {
    let chroot = chroot.replacen(
        "exec $BB chroot",
        "exec $BB unshare -m -p --propagation slave $BB chroot",
        1,
    );
    format!(
        "$BB unshare -p true 2>/dev/null || {{ echo \"hydo-oci: cannot start the service in a PID namespace of its own (pid_namespace: true needs the guest kernel's PID namespaces)\" >&2; exit 125; }}\n{chroot} {}\n",
        shq(&format!(
            "cd {workdir} || exit 127; exec /.hydo/busybox hush -c {} hydo-parent {user}{cmd}",
            shq(PIDNS_PARENT)
        ))
    )
}

/// `_scripts(o, home)`: the launcher (run) and `hydo-oci`'s helper (exec). `shares`: the service
/// whose tree this one uses (`root.share_images`): it is bind-mounted on this service's root first.
/// `epoch`: the fingerprint epoch whose launcher to write: from epoch 5 [`once_lines`] (with the
/// service's own `/tmp`), before it the launcher of Milestone 181.
fn scripts(o: &OciService, home: &str, shares: Option<&str>, epoch: u64) -> (String, String) {
    let defaults = hydo_image::defaults(epoch, "x86_64");
    let (once, own_tmp) = (defaults.oci_mounts_once, defaults.oci_own_tmp);
    let sys_rbind = defaults.oci_sys_rbind;
    // Milestone 424: Docker's /dev/shm for a service without one, from the fingerprint epoch 8
    let mut mounts = o.mounts.clone();
    if defaults.oci_dev_shm && !has_dev_shm(&mounts) {
        mounts.push(Mount {
            dst: DEV_SHM.into(),
            src: None,
            tmpfs: true,
            copy_up: false,
            size: Some(DEV_SHM_SIZE.into()),
            owner: None,
            overlay_only: false,
        });
    }
    let svc = &o.svc;
    let r = format!("/oci/{svc}");
    let mut env: Vec<String> = o
        .env
        .iter()
        .map(|(k, v)| shq(&format!("{k}={v}")))
        .collect();
    if !o.env.iter().any(|(k, _)| k == "HOME") {
        env.push(shq(&format!("HOME={home}")));
    }
    for k in PASS_ENV {
        env.push(format!("{k}=\"${k}\""));
    }
    // Milestone 512 (tentative number): Docker's HOSTNAME, the host name the service runs under
    // (its own in its UTS namespace, which the launcher and hydo-oci run in), unless the image or
    // env: sets it
    if o.hostname_env.unwrap_or(defaults.oci_hostname_env)
        && !o.env.iter().any(|(k, _)| k == "HOSTNAME")
    {
        env.push("HOSTNAME=\"$($BB hostname)\"".to_string());
    }
    if own_tmp && !o.env.iter().any(|(k, _)| k == "HYDO_BUGGIFY_FILE") {
        // the SDKs' BUGGIFY file is the guest's /tmp/hydo-buggify (hydo-control's buggify.rs)
        env.push(shq(&format!("HYDO_BUGGIFY_FILE=/{GUEST_TMP}/hydo-buggify")));
    }
    let layer = if o.writable {
        layer_lines(svc)
    } else if o.overlay {
        overlay_lines(svc)
    } else {
        String::new()
    };
    let chroot = format!(
        "exec $BB chroot $R /.hydo/busybox env -i {} /.hydo/busybox sh -c",
        env.join(" ")
    );
    // Milestone 447 (tentative number): a user id that the image does not name gets the group 0
    // from the fingerprint epoch 8, as Docker gives it
    let run_as = o.run_as(defaults.oci_uid_root_group);
    let user = if o.user.is_empty() {
        String::new()
    } else {
        format!("/.hydo/busybox chpst -u {} ", shq(&run_as))
    };
    // Milestone 428: the program's own parent process, as the service's user
    let parent = if o.own_parent.unwrap_or(defaults.oci_own_parent) {
        format!("/.hydo/busybox hush -c {} hydo-parent ", shq(PARENT))
    } else {
        String::new()
    };
    let run_tail = if o.pid_namespace {
        pidns_tail(&chroot, &shq(&o.workdir), &user, &o.final_cmd)
    } else {
        format!(
            "{chroot} {}\n",
            shq(&format!(
                "cd {} || exit 127; exec {user}{parent}{}",
                shq(&o.workdir),
                o.final_cmd
            ))
        )
    };
    let mut ex_tail = format!(
        "{chroot} {} {} \"$@\"\n",
        shq("cd \"$0\" || exit 127; exec \"$@\""),
        shq(&o.workdir)
    );
    // Milestone 431: the service's own readiness check (the host controller exports
    // HYDO_PROBE=<service>) runs as the service's user, as Docker runs a healthcheck
    if o.ready_as_user.unwrap_or(defaults.ready_as_user) && !o.user.is_empty() {
        ex_tail = format!(
            "[ \"$HYDO_PROBE\" = {} ] && {chroot} {} {} \"$@\"\n{ex_tail}",
            shq(&o.service),
            shq(&format!(
                "cd \"$0\" || exit 127; exec /.hydo/busybox chpst -u {} \"$@\"",
                shq(&run_as)
            )),
            shq(&o.workdir)
        );
    }
    let usage = format!(
        "[ $# -gt 0 ] || {{ echo \"usage: hydo-oci {svc} <command> [args]\" >&2; exit 2; }}\n"
    );
    if once {
        let top = format!(
            "#!/bin/busybox sh\n# generated by hvx/onboard/hydo_oci.py -- service {svc} from {}\nBB=/bin/busybox R={r}\n",
            o.img.config_digest
        );
        let fill_once = defaults.oci_copy_up_once;
        let mounts = once_lines(
            svc,
            &o.service,
            shares,
            &mounts,
            own_tmp,
            sys_rbind,
            fill_once,
            defaults.oci_tmp_copy_up,
            defaults.oci_tmpfs_overlay,
        );
        return (
            format!("{top}{}{layer}{mounts}{run_tail}", marker(o)),
            format!("{top}{usage}{layer}{mounts}{ex_tail}"),
        );
    }
    let mut head = format!(
        "#!/bin/busybox sh\n# generated by hvx/onboard/hydo_oci.py -- service {svc} from {}\nBB=/bin/busybox R={r}\n{layer}for d in {}; do $BB mountpoint -q $R/$d || $BB mount --bind /$d $R/$d || exit 125; done\n",
        o.img.config_digest,
        BINDS.join(" ")
    );
    if let Some(owner) = shares {
        // the shared tree first, then the binds and mounts on this service's own mount of it.
        // Once per boot: /proc/mounts decides, because busybox `mountpoint` compares the device
        // with the parent's, and a bind of the same root file system has the same device (a
        // restart stacked a second bind over the first and hid the service's own mounts).
        head = head.replacen(
            "for d in",
            &format!(
                "$BB grep -q \" $R \" /proc/mounts || $BB mount --bind /oci/{owner} $R || exit 125\nfor d in"
            ),
            1,
        );
    }
    if !o.mounts.is_empty() {
        head.push_str(&mount_lines(o));
    }
    let run = format!("{head}{}{run_tail}", marker(o));
    let ex = head.replacen("for d in", &format!("{usage}for d in"), 1) + &ex_tail;
    (run, ex)
}

/// An image service for the tests of other modules: `config` is the image's configuration
/// file, `mounts` the manifest's `mounts:` value.
#[cfg(test)]
pub(crate) fn test_service(svc: &str, config: Value, mounts: Value, writable: bool) -> OciService {
    OciService {
        svc: svc.into(),
        service: svc.into(),
        version: None,
        versioned: false,
        path: String::new(),
        img: Image {
            path: String::new(),
            src: Source::Dir(PathBuf::new()),
            manifest_digest: None,
            config_digest: "sha256:0".into(),
            config,
            layers: Vec::new(),
            ref_names: Vec::new(),
            diff_ids: Vec::new(),
            members: std::sync::OnceLock::new(),
        },
        final_cmd: String::new(),
        env: Vec::new(),
        workdir: "/".into(),
        user: String::new(),
        mounts: mounts_of(Some(mounts), svc).unwrap_or_else(|e| panic!("refused: {}", e.message())),
        writable,
        overlay: false,
        drop: Vec::new(),
        own_parent: None,
        pid_namespace: false,
        resolv_conf: None,
        ready_as_user: None,
        hostname_env: None,
        own_name: None,
        uts: false,
        nameless_uid: false,
    }
}

/// Docker's `/dev/shm` (Milestone 424): its place and its default size (`docker run
/// --shm-size`, Compose's `shm_size:`).
pub const DEV_SHM: &str = "/dev/shm";
pub const DEV_SHM_SIZE: &str = "64m";

/// Whether `mounts` has one on `/dev/shm`.
pub fn has_dev_shm(mounts: &[Mount]) -> bool {
    mounts
        .iter()
        .any(|m| m.dst.trim_end_matches('/') == DEV_SHM)
}

/// Milestone 392: the launcher of a service with versions says which of its trees runs, for
/// `hydo-oci` ([`HYDO_OCI_VERSIONS`]); "" for every other service.
fn marker(o: &OciService) -> String {
    if !o.versioned {
        return String::new();
    }
    format!(
        "$BB mkdir -p /tmp/hydo && echo {} > /tmp/hydo/oci-ver.{}\n",
        o.svc, o.service
    )
}

/// Milestone 392: `hydo-oci` of an image with a service that has versions. It runs the command in
/// the tree of the version that runs: for the service's own commands (`setup:`, `ready:`) the one
/// `$HYDO_VERSION` names, else the one its launcher last wrote into `/tmp/hydo/oci-ver.<svc>`.
const VERSIONS_PICK: &str = "t=\n\
if [ \"$HYDO_SVC\" = \"$s\" ] && [ -n \"$HYDO_VERSION\" ]; then t=$s@$HYDO_VERSION; [ -x /etc/hydo/oci/$t/exec ] || t=$s; fi\n\
[ -n \"$t\" ] || t=$(/bin/busybox cat /tmp/hydo/oci-ver.$s 2>/dev/null)\n\
[ -n \"$t\" ] && [ -x /etc/hydo/oci/$t/exec ] || t=$s\n";

fn hydo_oci_versions(netns: bool, uts: bool) -> String {
    let base = if netns {
        hydo_oci_netns(uts)
    } else {
        HYDO_OCI.to_string()
    };
    base.replacen("shift\n", &format!("shift\n{VERSIONS_PICK}"), 1)
        .replace(
            "/etc/hydo/oci/$s/exec \"$@\"",
            "/etc/hydo/oci/$t/exec \"$@\"",
        )
}

const HYDO_OCI: &str = "#!/bin/busybox sh\n\
# hydo-oci <service> <command> [args...]: run a command inside an image service's root, with the\n\
# image's env and working directory (as root). Generated by hvx/onboard/hydo_oci.py.\n\
s=$1\n\
[ -n \"$s\" ] && [ -x /etc/hydo/oci/$s/exec ] || { echo \"hydo-oci: no image service '$s'\" >&2; exit 127; }\n\
shift\n\
exec /etc/hydo/oci/$s/exec \"$@\"\n";

/// `hydo-oci` with network: bridge: the command runs in the service's network namespace and,
/// with `uts` (Milestone 488, tentative number), in its UTS namespace, with its own host name.
fn hydo_oci_netns(uts: bool) -> String {
    let s = HYDO_OCI.replace(
        "exec /etc/hydo/oci/$s/exec \"$@\"\n",
        "[ -e /tmp/hydo/ns/$s ] || { echo \"hydo-oci: no network namespace for $s\" >&2; exit 125; }\n\
exec /bin/busybox nsenter -n/tmp/hydo/ns/$s /etc/hydo/oci/$s/exec \"$@\"\n",
    );
    if uts {
        s.replace(
            "nsenter -n/tmp/hydo/ns/$s ",
            "nsenter -n/tmp/hydo/ns/$s -u/tmp/hydo/uts/$s ",
        )
    } else {
        s
    }
}

fn mounts_json(ms: &[Mount]) -> Value {
    Value::Array(
        ms.iter()
            .map(|m| {
                let mut o = Map::new();
                o.insert("dst".into(), Value::String(m.dst.clone()));
                o.insert(
                    "src".into(),
                    m.src.clone().map(Value::String).unwrap_or(Value::Null),
                );
                o.insert("tmpfs".into(), Value::Bool(m.tmpfs));
                o.insert("copy_up".into(), Value::Bool(m.copy_up));
                o.insert(
                    "size".into(),
                    m.size.clone().map(Value::String).unwrap_or(Value::Null),
                );
                Value::Object(o)
            })
            .collect(),
    )
}

/// Unpack a service's image into its tree: the layers in order, the bind mount points, hydo's
/// busybox and /etc/hosts (`hosts`).
fn unpack(
    o: &OciService,
    t: &mut Tree,
    tmpdir: &Path,
    busybox: &Path,
    hosts: &str,
    mut cache: Option<&mut LayerCache>,
) -> R<()> {
    // Milestone 456 (tentative number): the kept layers are looked up in the layers' order, as
    // before; the other layers are decompressed and checked in parallel threads, at most
    // [`build_threads`] tar files ahead of the one applied, and applied in order as before
    let mut plan: Vec<Layer> = Vec::new();
    for ((name, dig), diff) in o.img.layers.iter().zip(o.img.diff_ids.iter()) {
        let diff = diff
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| py::str_of(diff));
        let kept = cache.as_deref_mut().and_then(|c| c.take(&diff));
        plan.push((name.clone(), dig.clone(), diff, kept));
    }
    let lt = |k: usize| tmpdir.join(format!("layer-{k:03}.tar"));
    let todo: Vec<usize> = (0..plan.len())
        .filter(|k| !matches!(plan[*k].3, Some((_, Some(_)))))
        .collect();
    let ahead = build_threads();
    let img = &o.img;
    // how many of `todo` are applied, and whether the threads stop
    let gate = (
        std::sync::Mutex::new((0usize, false)),
        std::sync::Condvar::new(),
    );
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|sc| -> R<()> {
        let (tx, rx) = std::sync::mpsc::channel::<(usize, R<()>)>();
        for _ in 0..ahead.min(todo.len()) {
            let tx = tx.clone();
            let (plan, todo, gate, next, lt) = (&plan, &todo, &gate, &next, &lt);
            sc.spawn(move || loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if i >= todo.len() {
                    break;
                }
                {
                    let mut g = gate.0.lock().unwrap_or_else(|e| e.into_inner());
                    while i >= g.0 + ahead && !g.1 {
                        g = gate.1.wait(g).unwrap_or_else(|e| e.into_inner());
                    }
                    if g.1 {
                        break;
                    }
                }
                let k = todo[i];
                let (name, dig, diff, _) = &plan[k];
                let r = layer_to_file(img, name, dig.as_deref(), Some(diff.as_str()), &lt(k));
                if tx.send((i, r)).is_err() {
                    break;
                }
            });
        }
        drop(tx);
        let mut ready: HashMap<usize, R<()>> = HashMap::new();
        let mut done = 0usize;
        let res = (|| -> R<()> {
            for (k, (_, _, _, kept)) in plan.iter().enumerate() {
                if let Some((d, Some(mems))) = kept {
                    t.apply_kept(d, mems)?;
                    if let Some(c) = cache.as_deref_mut() {
                        c.linked += 1;
                    }
                    continue;
                }
                let r = loop {
                    if let Some(r) = ready.remove(&done) {
                        break r;
                    }
                    match rx.recv() {
                        Ok((i, r)) => {
                            ready.insert(i, r);
                        }
                        Err(_) => return Err("a thread that unpacks the layers ended".into()),
                    }
                };
                r?;
                t.apply_layer(&lt(k), kept.as_ref().map(|(d, _)| d.as_path()))?;
                if let (Some(c), Some(_)) = (cache.as_deref_mut(), kept) {
                    c.kept += 1;
                }
                fs::remove_file(lt(k)).map_err(|e| e.to_string())?;
                done += 1;
                let mut g = gate.0.lock().unwrap_or_else(|e| e.into_inner());
                g.0 = done;
                gate.1.notify_all();
            }
            Ok(())
        })();
        let mut g = gate.0.lock().unwrap_or_else(|e| e.into_inner());
        g.1 = true;
        gate.1.notify_all();
        res
    })?;
    // Milestone 434: `drop:`, as a last layer that deletes each path would
    for p in &o.drop {
        t.drop_path(p)?;
    }
    for d in BINDS {
        t.ensure_dir(d, if *d == "tmp" { 0o1777 } else { 0o755 })?;
    }
    t.ensure_dir(".hydo", 0o755)?;
    t.meta.insert(".hydo".into(), (S_IFDIR, 0o755, 0, 0));
    if hydo_image::defaults(hydo_image::EPOCH, "x86_64").oci_own_tmp {
        // the mount point of the guest's /tmp (Milestone 331)
        t.ensure_dir(GUEST_TMP, 0o755)?;
    }
    let bb = fs::read(busybox).map_err(|e| e.to_string())?;
    t.put_file(".hydo/busybox", &bb, 0o755)?;
    match &o.own_name {
        Some(l) => t.put_file("etc/hosts", format!("{hosts}{l}").as_bytes(), 0o644)?,
        None => t.put_file("etc/hosts", hosts.as_bytes(), 0o644)?,
    }
    // Milestone 431: as Docker writes each container's /etc/resolv.conf
    let defaults = hydo_image::defaults(hydo_image::EPOCH, "x86_64");
    if o.resolv_conf.unwrap_or(defaults.resolv_conf) {
        t.put_file(
            "etc/resolv.conf",
            crate::shell::resolv_conf_text(hydo_image::EPOCH).as_bytes(),
            0o644,
        )?;
    }
    Ok(())
}

/// A layer of [`unpack`]: its blob, compressed digest, uncompressed digest, and what the kept
/// layers have of it ([`LayerCache::take`]).
type Layer = (
    String,
    Option<String>,
    String,
    Option<(PathBuf, Option<Vec<Member>>)>,
);

/// Milestone 456 (tentative number): how many threads a build's parallel steps use (the layers'
/// decompression and checks): the machine's threads, at most 4.
pub fn build_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 4)
}

/// Milestone 456 (tentative number): `f` of each item in up to [`build_threads`] threads; the
/// answers in the items' order, or the first error in that order.
pub fn parallel_in_order<T: Sync, U: Send>(
    items: &[T],
    f: impl Fn(&T) -> R<U> + Sync,
) -> R<Vec<U>> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut got: Vec<(usize, R<U>)> = std::thread::scope(|sc| {
        let hs: Vec<_> = (0..build_threads().min(items.len()))
            .map(|_| {
                sc.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let Some(x) = items.get(i) else { break };
                        mine.push((i, f(x)));
                    }
                    mine
                })
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    if got.len() != items.len() {
        return Err("a build thread ended".into());
    }
    got.sort_by_key(|(i, _)| *i);
    got.into_iter().map(|(_, r)| r).collect()
}

/// Readiness commands that run a program the image does not have (no silent passes,
/// 2026-11-07): `hydo compose` turns a Compose healthcheck into `ready: ... hydo-oci <svc> <prog>
/// ...`, and an image without `<prog>` (the libSQL server's image has no `curl`) fails the
/// readiness check of every run, after its whole time limit. Called after [`stage`] or
/// The MiB of `b` bytes, rounded up.
fn mib_of(b: u64) -> u64 {
    b.div_ceil(1 << 20)
}

/// `a`, `a and b`, `a, b and c`.
fn and_words(v: &[String]) -> String {
    match v {
        [] => String::new(),
        [a] => a.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The services that run one image, and what `root.share_images: true` does for them.
fn share_words(groups: &[String]) -> String {
    match groups {
        [one] => format!("{one} run one image: root.share_images: true unpacks it once"),
        _ => format!(
            "{} run one image, {}: root.share_images: true unpacks each image once",
            groups[0],
            groups[1..]
                .iter()
                .map(|g| format!("{g} another"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Milestone 338: about how many MiB of an arm64 root hydo's own files take besides the image
/// services' trees: the agent, busybox, `tc`, `ip` and `iptables` with their libraries, and each
/// tree's copy of busybox. Measured on the Mac engine: a root of the busybox image (2 MiB) took
/// 13.5 MiB of `Shmem` with `network: bridge`.
pub const ROOT_BASE_MIB: u64 = 12;
/// The same files compressed in the initramfs (the busybox image's root was 6.1 MiB).
pub const ROOT_BASE_GZ_MIB: u64 = 5;

/// The MiB that the Linux guest kernel keeps of `ram` MiB of guest RAM before the root is
/// unpacked: its own code and data and a page struct per page. `MemTotal` was 935 MiB of 1,024
/// and 1,942 MiB of 2,048 on the Mac engine; this errs a few MiB high.
fn kernel_keeps(ram: u64) -> u64 {
    80 + ram / 56
}

/// Milestone 338: the MiB that an initramfs root of `ram` MiB of guest RAM may take unpacked
/// when its archive is `zipped` MiB. The kernel holds the archive in RAM while it unpacks it,
/// into a tmpfs that Linux gives half of the RAM it has then (`totalram_pages() / 2`), so the
/// archive halves the room twice. PostgreSQL 16.4's root of 467 MiB beside its 142 MiB archive
/// failed with `Initramfs unpacking failed` in 1,024 MiB (room for about 396 MiB) and fitted in
/// 2,048.
pub fn initramfs_room(ram: u64, zipped: u64) -> u64 {
    ram.saturating_sub(kernel_keeps(ram) + zipped) / 2
}

/// The least `guest.ram_mib`, in steps of 256 MiB, whose [`initramfs_room`] holds a root of
/// `unpacked` MiB with an archive of `zipped` MiB.
pub fn ram_for_initramfs(unpacked: u64, zipped: u64) -> u64 {
    let mut ram = 256;
    while initramfs_room(ram, zipped) < unpacked {
        ram += 256;
    }
    ram
}

/// The MiB of guest RAM that the files of a staged root take in a tmpfs: each file once (a hard
/// link's other paths take nothing, as the archive of the fingerprint epoch 5 writes them), in
/// whole pages of 4 KiB (Milestone 338).
pub fn tmpfs_mib(root: &Path) -> Result<u64, Fail> {
    use std::os::unix::fs::MetadataExt;
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0u64;
    for w in fsx::walk(root)? {
        for f in &w.files {
            let p = w.dir.join(f);
            let Ok(st) = fs::symlink_metadata(&p) else {
                continue;
            };
            if st.file_type().is_file() && (st.nlink() < 2 || seen.insert((st.dev(), st.ino()))) {
                bytes += st.len().div_ceil(4096) * 4096;
            }
        }
    }
    Ok(mib_of(bytes))
}

/// Milestone 374: an image service that runs as another user than root and keeps its data on a
/// file system of its own (`storage:` with `size_mib:`). hydo makes that file system empty and
/// owned by root, so the service cannot write to it: every rqlite node (uid 1000) stopped with
/// `mkdir /rqlite/file/data: permission denied` (open item 189). One warning per such service
/// whose `setup:` has no `chown`, naming the fix.
pub fn storage_owner_warnings(oci: &[OciService], m: &Value) -> Vec<String> {
    let st = hydo_manifest::storage::of_manifest(m);
    let mut out = Vec::new();
    for o in oci.iter().filter(|o| !o.user.is_empty()) {
        let Some((_, s)) = st.iter().find(|(n, s)| *n == o.svc && s.size_mib.is_some()) else {
            continue;
        };
        let setup = m
            .get("services")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|x| x.get("name").and_then(Value::as_str) == Some(o.svc.as_str()))
            .and_then(|x| x.get("setup"))
            .map(|v| match v {
                Value::Array(a) => a.iter().map(py::str_of).collect::<Vec<_>>().join(" "),
                v => py::str_of(v),
            })
            .unwrap_or_default();
        if setup
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w == "chown")
        {
            continue;
        }
        let dir = format!("/data/{}", s.dir);
        let place = o
            .mounts
            .iter()
            .find(|mt| {
                mt.src
                    .as_deref()
                    .is_some_and(|x| x.trim_end_matches('/') == dir)
            })
            .map(|mt| format!(" (the service's {})", mt.dst))
            .unwrap_or_default();
        // the guest's busybox runs setup: and knows no user name of the image
        let numeric = o
            .user
            .split(':')
            .all(|p| p.bytes().all(|b| b.is_ascii_digit()));
        let how = if numeric {
            format!("`setup: chown {} {dir}`", o.user)
        } else {
            format!(
                "`setup: chown <uid>:<gid> {dir}`, with the numbers of the user {} in the \
                 image's /etc/passwd (setup: runs in the guest, which does not know the name)",
                o.user
            )
        };
        out.push(format!(
            "{}: the image runs as the user {}. Its storage {dir}{place} is a file system of its \
             own, which starts empty and owned by root, so the service cannot write to it. Give \
             the service {how}",
            o.svc, o.user
        ));
    }
    out
}

/// Milestone 338: the warning for an initramfs root of `unpacked` MiB with an archive of
/// `zipped` MiB in `ram` MiB of guest RAM, or None when it fits. `what` names the root's parts.
pub fn initramfs_warning(unpacked: u64, zipped: u64, ram: u64, what: &str) -> Option<String> {
    let room = initramfs_room(ram, zipped);
    if unpacked <= room {
        return None;
    }
    let need = ram_for_initramfs(unpacked, zipped);
    let max = hydo_manifest::RAM_MIB_MAX as u64;
    let fix = if need > max {
        format!(
            "even at the most guest RAM, {max} MiB, the root does not fit: put the root on the \
             disk with guest.root: disk"
        )
    } else {
        format!("guest.ram_mib: {need} or more gives the root the room (now {ram})")
    };
    Some(format!(
        "the root takes about {unpacked} MiB of the guest's RAM unpacked ({what}), and on the \
         Mac engine the root lives there: the kernel holds the compressed root, about {zipped} \
         MiB, while it unpacks it into a file system that Linux gives half of the RAM it has \
         then, about {room} MiB of guest.ram_mib: {ram}. The guest stops at boot with \
         `Initramfs unpacking failed`. To fix it: {fix}"
    ))
}

/// Milestone 324: whether the image services' roots fit where the engine keeps them, before the
/// build unpacks them. Four services of one 1.2 GB image gave four roots in the initramfs, a
/// 2.0 GB `cpio.gz`, and roots that did not fit in the Mac's guest RAM; the hvx engine takes at
/// most 4 GiB of root and data disk together (`HVX_DISK_MAX`, which the ClickHouse onboarding
/// met). The size of each image comes from its layers ([`Image::unpacked_bytes`]), so the
/// estimate needs no unpacking and runs for `--check` too.
///
/// - arm64 with the root in the initramfs: the root is a tmpfs in the guest's RAM, which Linux
///   gives at most half of what it has while it holds the compressed root
///   ([`initramfs_room`]). Since Milestone 338 the estimate counts the whole root: the trees, 8 %
///   more for their files' whole pages, and hydo's own files ([`ROOT_BASE_MIB`]); the archive
///   is the layers as stored and hydo's own files compressed ([`ROOT_BASE_GZ_MIB`]).
/// - x86_64, and arm64 with `guest.root: disk`: the root partition (1.3 times its content, as
///   the build sizes it) and the data disk must fit in [`crate::image::disk_max_bytes`]. Since
///   Milestone 367 the services' own file systems (`storage.size_mib`) count too: the build
///   puts them on the disk after the data partition.
///
/// One warning, or none when the roots fit or an image cannot be read (the build says why).
///
/// Milestone 434: the layers' records count a file that a later layer deletes or replaces, and
/// each hard link, again (Zulip's tree of 2,362 MiB read 2,696 MiB). So a root that comes within
/// a tenth of the room by the records is measured again from the layers' members
/// ([`Image::tree_bytes`]: each final file once, without the paths of `drop:`), and only that
/// measure warns.
pub fn root_fit_warnings(oci: &[OciService], m: &Value, arch: &str) -> Vec<String> {
    if root_fit_with(oci, m, arch, false).is_empty() {
        return Vec::new();
    }
    root_fit_with(oci, m, arch, true)
}

/// How a service keeps its tree, for the size estimates.
#[derive(Clone, Copy, PartialEq)]
enum TreeKind {
    /// In the root, shared with `root.share_images`.
    Plain,
    /// `writable: true`: its own copy, on the data disk on x86_64.
    Layer,
    /// `writable: overlay` (Milestone 434): its own tree in the root, and room for its changes
    /// on the data disk ([`UPPER_MIB`]).
    Overlay,
}

fn tree_kind(o: &OciService) -> TreeKind {
    if o.writable {
        TreeKind::Layer
    } else if o.overlay {
        TreeKind::Overlay
    } else {
        TreeKind::Plain
    }
}

/// The trees of [`root_fit_warnings`] and [`x86_disk`]: by [`OciService::tree_key`], in service
/// order, with their services, how each keeps the tree, and the tree's bytes, from the layers'
/// records or (`exact`) their members. None when an image cannot be read.
#[allow(clippy::type_complexity)]
fn image_trees(
    oci: &[OciService],
    exact: bool,
) -> Option<Vec<(String, Vec<String>, Vec<TreeKind>, u64)>> {
    let mut images: Vec<(String, Vec<String>, Vec<TreeKind>, u64)> = Vec::new();
    for o in oci {
        let d = o.tree_key();
        match images.iter_mut().find(|x| x.0 == d) {
            Some(x) => {
                x.1.push(o.svc.clone());
                x.2.push(tree_kind(o));
            }
            None => {
                let n = if exact {
                    o.img.tree_bytes_without(&o.drop).ok()?
                } else {
                    o.img.unpacked_bytes().ok()?
                };
                images.push((d, vec![o.svc.clone()], vec![tree_kind(o)], n));
            }
        }
    }
    Some(images)
}

/// The room that the overlay services' changes take on the data disk, in MiB (Milestone 434).
fn uppers_mib(oci: &[OciService]) -> u64 {
    oci.iter().filter(|o| o.overlay).count() as u64 * UPPER_MIB
}

/// [`root_fit_warnings`]: `exact` reads the layers' members and warns when the root does not
/// fit; without it the layers' records warn when the root comes within a tenth of the room.
fn root_fit_with(oci: &[OciService], m: &Value, arch: &str, exact: bool) -> Vec<String> {
    if oci.is_empty() {
        return Vec::new();
    }
    // the share of the room that the estimate may fill without a warning, in percent
    let full = if exact { 100 } else { 90 };
    let share = m.get("root").and_then(|r| r.get("share_images")) == Some(&Value::Bool(true));
    // the images by tree key, in service order, with their services and size in MiB
    let Some(mut images) = image_trees(oci, exact) else {
        return Vec::new();
    };
    for x in images.iter_mut() {
        x.3 = mib_of(x.3);
    }
    // each image's layers as stored, in MiB (Milestone 338)
    let mut stored: Vec<u64> = Vec::new();
    for x in &images {
        let Some(o) = oci.iter().find(|o| o.tree_key() == x.0) else {
            return Vec::new();
        };
        let Ok(z) = o.img.stored_bytes() else {
            return Vec::new();
        };
        // Milestone 523 (tentative number): the measured tree is what the archive holds; the
        // layers as stored also hold the files that a later layer deletes or replaces, so the
        // archive is the stored bytes in the share of the tree in the layers' own bytes
        // (Leantime's layers of 514 MiB gave a root that unpacked at 2048 MiB of guest RAM,
        // where the check counted the stored bytes and asked for 2560)
        let z = if exact {
            match o.img.unpacked_bytes() {
                Ok(u) if u > 0 => {
                    let tree = o.img.tree_bytes_without(&o.drop).unwrap_or(u);
                    (z as u128 * tree.min(u) as u128 / u as u128) as u64
                }
                _ => z,
            }
        } else {
            z
        };
        stored.push(mib_of(z));
    }
    // the trees as the build stages them: a writable service's tree is its own and goes to the
    // data disk on x86_64; an overlay service's is its own in the root; the others are one per
    // service, or one per image when shared
    let on_x86 = arch != "arm64";
    let trees = |shared: bool| -> (u64, u64) {
        let (mut root, mut layers) = (0u64, 0u64);
        for (_, _, kinds, n) in &images {
            let plain = kinds.iter().filter(|k| **k == TreeKind::Plain).count() as u64;
            let own = kinds.iter().filter(|k| **k == TreeKind::Layer).count() as u64;
            let over = kinds.iter().filter(|k| **k == TreeKind::Overlay).count() as u64;
            let plain = if shared { plain.min(1) } else { plain };
            root += n * (plain + over);
            if on_x86 {
                layers += n * own;
            } else {
                root += n * own;
                layers += n * own;
            }
        }
        (root, layers)
    };
    let (root_now, layers) = trees(share);
    let (root_shared, _) = trees(true);
    let detail: Vec<String> = images
        .iter()
        .map(|(_, names, _, n)| {
            if names.len() == 1 {
                format!("{}: {n} MiB", names[0])
            } else {
                format!("{}: {n} MiB each", and_words(names))
            }
        })
        .collect();
    let groups: Vec<String> = images
        .iter()
        .filter(|(_, _, w, _)| w.iter().filter(|x| **x == TreeKind::Plain).count() > 1)
        .map(|(_, names, _, _)| and_words(names))
        .collect();
    let can_share = !share && root_shared < root_now;
    let get = |sec: &str, k: &str| m.get(sec).and_then(|s| s.get(k)).and_then(Value::as_u64);
    if !on_x86 && !crate::arm64::root_on_disk(m) {
        let ram = get("guest", "ram_mib").unwrap_or(1024);
        // the whole root unpacked, and its archive (Milestone 338)
        let whole = |trees: u64, shared: bool| -> (u64, u64) {
            let zipped: u64 = images
                .iter()
                .zip(&stored)
                .map(|((_, _, w, _), z)| {
                    let plain = w.iter().filter(|x| **x == TreeKind::Plain).count() as u64;
                    let own = w.len() as u64 - plain;
                    z * (if shared { plain.min(1) } else { plain } + own)
                })
                .sum();
            // Milestone 523 (tentative number): the measured tree counts each file in whole
            // blocks of 4 KiB already ([`Image::tree_bytes`]); the 8 % for the pages is for the
            // layers' own sizes only (changedetection.io's root booted in 3072 MiB, where the
            // check counted 8 % on top of the measure and asked for 3328)
            let pages = if exact {
                trees
            } else {
                (trees * 108).div_ceil(100)
            };
            (pages + ROOT_BASE_MIB, zipped + ROOT_BASE_GZ_MIB)
        };
        let (unpacked, zipped) = whole(root_now, share);
        let room = initramfs_room(ram, zipped);
        if unpacked * 100 <= room * full {
            return Vec::new();
        }
        let (su, sz) = whole(root_shared, true);
        let need = if can_share {
            ram_for_initramfs(su, sz)
        } else {
            ram_for_initramfs(unpacked, zipped)
        };
        let max = hydo_manifest::RAM_MIB_MAX as u64;
        let mut fix = Vec::new();
        if can_share {
            fix.push(format!(
                "{}, {root_shared} MiB in all",
                share_words(&groups)
            ));
        }
        if need > max {
            fix.push(format!(
                "even at the most guest RAM, {max} MiB, the roots do not fit: put the root on \
                 the disk with guest.root: disk"
            ));
        } else if need > ram {
            fix.push(format!(
                "guest.ram_mib: {need} or more gives the roots the room (now {ram})"
            ));
        }
        return vec![format!(
            "the image services' roots need about {root_now} MiB unpacked ({}), and the whole \
             root about {unpacked} MiB of the guest's RAM with hydo's own files. On the Mac \
             engine the root lives there: the kernel holds the compressed root, about {zipped} \
             MiB, while it unpacks it into a file system that Linux gives half of the RAM it has \
             then, about {room} MiB of guest.ram_mib: {ram}. The guest stops at boot with \
             `Initramfs unpacking failed`. To fix it: {}",
            detail.join("; "),
            fix.join("; ")
        )];
    }
    let data = get("data", "size_mib").unwrap_or(512);
    // the services' own file systems come on top of the data disk (Milestone 367), and so does
    // the room for the overlay services' changes (Milestone 434)
    let vols = crate::image::volumes_mib(m);
    let uppers = uppers_mib(oci);
    let disk_of = |root: u64| {
        (root * 13 / 10).div_ceil(64) * 64
            + data
            + (layers * 13 / 10).div_ceil(64) * 64
            + uppers
            + vols
    };
    let max = crate::image::disk_max_bytes() >> 20;
    let disk = disk_of(root_now);
    if disk * 100 <= max * full {
        return Vec::new();
    }
    let mut fix = Vec::new();
    if can_share {
        fix.push(format!(
            "{}, a disk of about {} MiB",
            share_words(&groups),
            disk_of(root_shared)
        ));
    }
    fix.push(format!(
        "a smaller data.size_mib (now {data}){} or fewer image services; guest.ram_mib does not \
         help, because the root is on the disk",
        if vols > 0 {
            ", smaller storage size_mib values (data.size_mib needs only the run's own files)"
        } else {
            ""
        }
    ));
    vec![format!(
        "the image services' roots need about {root_now} MiB unpacked ({}), so the disk would be \
         about {disk} MiB (the root partition at 1.3 times its content, and the data disk of \
         {data} MiB{}{}), more than the {max} MiB of root and data disk together that {} \
         takes (it refuses the image). To fix it: {}",
        detail.join("; "),
        if layers > 0 {
            " with the writable services' layers"
        } else {
            ""
        },
        if vols > 0 {
            format!(", and the services' own file systems of {vols} MiB on top of it")
        } else {
            String::new()
        },
        crate::image::disk_engine(),
        fix.join("; ")
    )]
}

/// Milestone 407: the disk of an x86_64 image as the build lays it out, from the manifest and
/// the images' layers, before anything is unpacked. `base` is what the build adds to the root
/// besides the image services' trees (the store closures, hydo's programs, `root.files`), in
/// bytes as `du` counts them. The disk is the 1 MiB before the root partition, the root
/// partition (`root.size_mib`, else 1.3 times the root's content in steps of 64 MiB, at least
/// 64), the data partition (`data.size_mib` and the `writable: true` services' layers at 1.3
/// times their content), and the services' own file systems. The hvx engine refuses a disk of
/// more than [`crate::image::disk_max_bytes`] at the boot (`HVX_SET_DISK: Invalid argument`).
///
/// Gitea's root of 3,584 MiB and data disk of 512 MiB made a disk 1 MiB over, and RocketMQ's
/// root of 640 MiB beside 1,792 MiB of data and 1,668 MiB of own file systems one 5 MiB over:
/// `--check` printed OK for both after Milestone 367, which counted neither the partition table
/// nor hydo's own files. The trees' sizes come from the layers' records first
/// ([`Image::unpacked_bytes`]); only a disk within a tenth of the limit reads the layers'
/// members ([`Image::tree_bytes`]), so that `--check` stays fast for the others. Some(the
/// refusal) when the disk is larger than the engine maps.
pub fn x86_disk_refusal(oci: &[OciService], m: &Value, base: u64) -> Option<String> {
    let max = crate::image::disk_max_bytes() >> 20;
    let cheap = x86_disk(oci, m, base, false)?;
    if cheap.total * 10 <= max * 9 {
        return None;
    }
    let d = x86_disk(oci, m, base, true)?;
    if d.total <= max {
        return None;
    }
    let root = if d.explicit {
        format!("the root partition of root.size_mib {}", d.rmib)
    } else {
        format!(
            "the root partition of {} MiB (1.3 times its content of about {} MiB: {}, and \
             hydo's own files of {} MiB)",
            d.rmib,
            d.content,
            d.detail.join("; "),
            mib_of(base)
        )
    };
    let mut parts = vec![
        "1 MiB of partition table".to_string(),
        root,
        format!("data.size_mib {}", d.data),
    ];
    if d.layers > 0 {
        parts.push(format!("{} MiB of the writable services' layers", d.layers));
    }
    if d.vols > 0 {
        parts.push(format!(
            "the services' own file systems of {} MiB with 1 MiB before each",
            d.vols
        ));
    }
    let mut fix = vec![format!(
        "a smaller data.size_mib (it needs only the run's own files: the services' own file \
         systems come on top of it){}",
        if d.vols > 0 {
            ", smaller storage size_mib values"
        } else {
            ""
        }
    )];
    if d.explicit {
        fix.push("a smaller root.size_mib, or none (the build then sizes the root)".into());
    }
    if let Some((groups, shared)) = &d.share {
        fix.push(format!(
            "{}, a disk of about {shared} MiB",
            share_words(groups)
        ));
    }
    fix.push("fewer or smaller images; guest.ram_mib does not help".into());
    // Milestone 445 (tentative number): an image that alone needs more than the engine maps
    // (Windmill's tree of 4,133 MiB): only `drop:` makes it fit, and its largest folders say
    // where to look
    for (key, names, mib, alone) in d.largest.iter().filter(|x| x.3 > max).take(3) {
        let big = oci
            .iter()
            .find(|o| o.tree_key() == *key)
            .and_then(|o| o.img.largest_folders(&o.drop, 8).ok())
            .unwrap_or_default();
        fix.push(format!(
            "the image of {} alone is a tree of {mib} MiB, a disk of about {alone} MiB with \
             the smallest data disk, so leave the paths that {} not use out of it with `drop:` \
             (MANIFEST.md, \"Paths left out of an image\"){}",
            and_words(names),
            if names.len() == 1 {
                "it does"
            } else {
                "they do"
            },
            if big.is_empty() {
                String::new()
            } else {
                format!(
                    "; its largest folders: {}",
                    big.iter()
                        .map(|(p, m)| format!("{p} ({m} MiB)"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        ));
    }
    Some(format!(
        "hydo-build: the disk would be about {} MiB ({}), more than the {max} MiB that {} maps: \
         it refuses the image at the boot. To fix it: {}",
        d.total,
        and_words(&parts),
        crate::image::disk_engine(),
        fix.join("; ")
    ))
}

/// The sizes of [`x86_disk_refusal`], in MiB.
struct X86Disk {
    total: u64,
    rmib: u64,
    explicit: bool,
    content: u64,
    data: u64,
    layers: u64,
    vols: u64,
    /// Each image's tree, in words.
    detail: Vec<String>,
    /// The services that could share one tree, and the disk with `root.share_images: true`.
    share: Option<(Vec<String>, u64)>,
    /// The images, the largest first: each one's tree key, services, tree in MiB, and the disk
    /// that it alone needs (Milestone 445, tentative number).
    largest: Vec<(String, Vec<String>, u64, u64)>,
}

/// The disk of [`x86_disk_refusal`]; `exact` reads the layers' members. None when an image
/// cannot be read (the build says why).
fn x86_disk(oci: &[OciService], m: &Value, base: u64, exact: bool) -> Option<X86Disk> {
    let share = m.get("root").and_then(|r| r.get("share_images")) == Some(&Value::Bool(true));
    let get = |sec: &str, k: &str| m.get(sec).and_then(|s| s.get(k)).and_then(Value::as_u64);
    let explicit = get("root", "size_mib").filter(|n| *n != 0);
    let data = get("data", "size_mib").unwrap_or(512);
    let vols = crate::image::volumes_mib(m);
    // the images by tree key, in service order: their services, how each keeps the tree, and
    // bytes
    let images = image_trees(oci, exact)?;
    // as the build stages them: a writable service's tree goes to the data disk, an overlay
    // service's is its own in the root; the others are one per service, or one per image when
    // shared
    let trees = |shared: bool| -> (u64, u64) {
        let (mut root, mut layers) = (0u64, 0u64);
        for (_, _, kinds, n) in &images {
            let plain = kinds.iter().filter(|k| **k == TreeKind::Plain).count() as u64;
            let own = kinds.iter().filter(|k| **k == TreeKind::Layer).count() as u64;
            let over = kinds.iter().filter(|k| **k == TreeKind::Overlay).count() as u64;
            let plain = if shared { plain.min(1) } else { plain };
            root += n * (plain + over);
            layers += n * own;
        }
        (root, layers)
    };
    let uppers = uppers_mib(oci);
    // the build: du -sm of the staged tree, 1.3 times that, rounded up to 64 MiB, at least 64
    let part = |bytes: u64| ((mib_of(bytes) * 13 / 10).div_ceil(64) * 64).max(64);
    let disk = |shared: bool| -> (u64, u64, u64, u64) {
        let (root, layers) = trees(shared);
        let content = mib_of(root + base);
        let rmib = explicit.unwrap_or_else(|| part(root + base));
        // the writable layers: 1.3 times their content in steps of 64 MiB, and the room for the
        // overlay services' changes (Milestone 434)
        let lmib = (mib_of(layers) * 13 / 10).div_ceil(64) * 64 + uppers;
        (1 + rmib + data + lmib + vols, rmib, content, lmib)
    };
    let (total, rmib, content, layers) = disk(share);
    let detail = images
        .iter()
        .map(|(_, names, _, n)| match (names.len(), share) {
            (1, _) => format!("{}: {} MiB", names[0], mib_of(*n)),
            (_, true) => format!(
                "{}: one tree of {} MiB (root.share_images)",
                and_words(names),
                mib_of(*n)
            ),
            _ => format!("{}: {} MiB each", and_words(names), mib_of(*n)),
        })
        .collect();
    let groups: Vec<String> = images
        .iter()
        .filter(|(_, _, w, _)| w.iter().filter(|x| **x == TreeKind::Plain).count() > 1)
        .map(|(_, names, _, _)| and_words(names))
        .collect();
    let shared = disk(true).0;
    let share = (!share && explicit.is_none() && shared < total).then_some((groups, shared));
    // Milestone 445 (tentative number): the images, the largest first, and the disk that each
    // alone needs with the smallest data disk that `hydo onboard --auto` gives (256 MiB)
    let mut largest: Vec<(String, Vec<String>, u64, u64)> = images
        .iter()
        .map(|(k, names, _, n)| {
            (
                k.clone(),
                names.clone(),
                mib_of(*n),
                1 + part(n + base) + 256,
            )
        })
        .collect();
    largest.sort_by(|a, b| b.2.cmp(&a.2));
    Some(X86Disk {
        total,
        rmib,
        explicit: explicit.is_some(),
        content,
        data,
        layers,
        vols,
        detail,
        share,
        largest,
    })
}

/// [`stage_with`] with the same `share` and `layers`, so that each service's tree is looked at
/// where it was unpacked (its own `R/oci/<svc>`, the tree it shares with `root.share_images`, or
/// its `writable: true` layer on the staged data partition); one warning per such command.
pub fn ready_warnings(
    oci: &[OciService],
    root: &Path,
    m: &Value,
    share: bool,
    layers: Option<&Path>,
) -> Vec<String> {
    ready_warnings_in(&service_trees(oci, root, share, layers), m)
}

/// Image services whose image has the glibc 2.28 of Red Hat Enterprise Linux 8 and its rebuilds
/// (AlmaLinux 8, Rocky Linux 8, UBI 8, CentOS 8), in a manifest with `guest.cpu: v3` and
/// `guest.cpu_cache: false` (M203, no silent passes): that glibc takes its copy thresholds from
/// the CPUID cache leaves, which are empty with the key off, and its AVX `memcpy` then fails at
/// once (a segfault in `libc-2.28.so`; at v2 it uses another copy, which works). An image built
/// by this hydo has the leaves when the key is absent (fingerprint epoch 2, M204). x86_64 only
/// (the caller's). Called as [`ready_warnings`].
pub fn cpu_cache_warnings(
    oci: &[OciService],
    root: &Path,
    m: &Value,
    share: bool,
    layers: Option<&Path>,
) -> Vec<String> {
    cpu_cache_warnings_in(&service_trees(oci, root, share, layers), m)
}

/// [`cpu_cache_warnings`] for image services given as (service, the image's PATH, its tree).
fn cpu_cache_warnings_in(paths: &[(String, String, PathBuf)], m: &Value) -> Vec<String> {
    let g = m.get("guest");
    let on = g.and_then(|g| g.get("cpu_cache")).and_then(Value::as_bool) != Some(false);
    let v3 = g.and_then(|g| g.get("cpu")).and_then(Value::as_str) == Some("v3");
    if on || !v3 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (svc, _, tree) in paths {
        let libc = ["usr/lib64/libc-2.28.so", "lib64/libc-2.28.so"]
            .into_iter()
            .find(|p| fsx::lexists(&tree.join(p)));
        if let (Some(libc), true) = (libc, fsx::lexists(&tree.join("etc/redhat-release"))) {
            out.push(format!(
                "services: {svc}: its image has the glibc 2.28 of Red Hat Enterprise Linux 8's \
                 family (/{libc}), whose AVX memcpy fails when CPUID describes no caches, and \
                 this manifest has guest.cpu: v3 with guest.cpu_cache: false: its programs \
                 would end with a segfault in libc-2.28.so; remove guest.cpu_cache: false (the \
                 default gives the cache leaves; MANIFEST.md \"The CPU's caches\")"
            ));
        }
    }
    out
}

/// Each image service's unpacked tree as (service, the image's PATH, its tree): its own
/// `R/oci/<svc>`, the tree it shares with `root.share_images`, or its `writable: true` layer on
/// the staged data partition.
fn service_trees(
    oci: &[OciService],
    root: &Path,
    share: bool,
    layers: Option<&Path>,
) -> Vec<(String, String, PathBuf)> {
    oci.iter()
        .enumerate()
        .map(|(i, o)| {
            let p = o
                .env
                .iter()
                .find(|(k, _)| k == "PATH")
                .map(|(_, v)| v.clone());
            let tree = match layers {
                Some(l) if o.writable => l.join(".hydo/layers").join(&o.svc),
                _ => {
                    // the first earlier service of the same image that is not writable
                    let owner = oci[..i]
                        .iter()
                        .find(|x| {
                            share && !o.own_tree() && !x.own_tree() && x.tree_key() == o.tree_key()
                        })
                        .map_or(o.svc.as_str(), |x| x.svc.as_str());
                    root.join("oci").join(owner)
                }
            };
            (
                o.svc.clone(),
                p.unwrap_or_else(|| DEFAULT_PATH.to_string()),
                tree,
            )
        })
        .collect()
}

/// [`ready_warnings`] for image services given as (service, the image's PATH, its tree).
fn ready_warnings_in(paths: &[(String, String, PathBuf)], m: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let services = m.get("services").and_then(Value::as_array);
    for s in services.into_iter().flatten() {
        let name = s.get("name").and_then(Value::as_str).unwrap_or("");
        let Some(ready) = s.get("ready").and_then(Value::as_str) else {
            continue;
        };
        let w: Vec<&str> = ready.split_whitespace().collect();
        for (i, tok) in w.iter().enumerate() {
            if *tok != "hydo-oci" && !tok.ends_with("/hydo-oci") {
                continue;
            }
            let (Some(svc), Some(prog)) = (w.get(i + 1), w.get(i + 2)) else {
                continue;
            };
            // a word the shell expands or a quoted one cannot be looked up here
            if prog.starts_with('-') || prog.contains(['$', '"', '\'', '`', '(', ';', '|', '&']) {
                continue;
            }
            let Some((_, path, base)) = paths.iter().find(|(s, _, _)| s.as_str() == *svc) else {
                continue;
            };
            let found = if prog.contains('/') {
                fsx::lexists(&base.join(prog.trim_start_matches('/')))
            } else {
                path.split(':')
                    .filter(|d| !d.is_empty())
                    .any(|d| fsx::lexists(&base.join(d.trim_start_matches('/')).join(prog)))
            };
            if !found {
                out.push(format!(
                    "services: {name}: ready: runs {prog} inside the image of {svc} (hydo-oci), \
                     and that image has no {prog} (PATH {path}): the readiness check would fail \
                     in every run; use a program the image has, or the guest's busybox outside \
                     hydo-oci (for example wget -q -O /dev/null http://<addr>:<port>/<path>)"
                ));
            }
        }
    }
    out
}

/// `stage(oci, R, busybox, tmpdir, netns, share)`: flatten every image service's image into
/// `R/oci/<svc>`, add the launchers. Returns the owners and modes of everything under R/oci.
///
/// `share` (`root.share_images: true`, opt-in): a service whose image (by config digest) an
/// earlier service already unpacked gets no tree of its own: its `R/oci/<svc>` is an empty
/// directory, and its launcher bind-mounts the first service's tree there before anything else
/// (a plain bind, so the first service's own mounts are not seen through it: each service keeps
/// its own /tmp, /data, volumes and tmpfs mounts on its own mount point). The mount points of
/// every sharing service's `mounts:` are made in the one tree. Opt-in because it changes the
/// bytes of every image whose services share an image (libSQL's primary and replica: one tree
/// instead of two copies of a 576 MiB root).
pub fn stage(
    oci: &mut [OciService],
    root: &Path,
    busybox: &Path,
    tmpdir: &Path,
    netns: bool,
    share: bool,
    io: &mut Io,
) -> Result<HashMap<String, MetaEntry>, Fail> {
    stage_with(
        oci, root, busybox, tmpdir, netns, share, None, None, None, io,
    )
    .map(|(m, _)| m)
}

/// Owners and modes by path.
pub type Metas = HashMap<String, MetaEntry>;

/// Milestone 473 (tentative number): the trees that the loop of [`stage_with`] unpacks for a
/// service of their own (not a tree that another service shares, not a writable service's
/// layer), unpacked before the loop on up to four threads, each with a scratch folder of its own;
/// keyed by the service's index. A tree's files depend on its image alone. The folders
/// `/oci/<service>` are made first, in the services' order, as the loop makes them, so that a
/// file system made from the root (`mke2fs -d` reads folders in their order on disk) stays the
/// same. Two trees at least, else nothing.
fn unpack_early(
    oci: &[OciService],
    root: &Path,
    busybox: &Path,
    tmpdir: &Path,
    share: bool,
    layers: Option<&Path>,
    hosts: &str,
) -> Result<HashMap<usize, R<Tree>>, Fail> {
    let mut keys: Vec<String> = Vec::new();
    let mut jobs: Vec<usize> = Vec::new();
    for (i, o) in oci.iter().enumerate() {
        if share && !o.own_tree() && keys.contains(&o.tree_key()) {
            continue;
        }
        if !o.own_tree() {
            keys.push(o.tree_key());
        }
        if !(o.writable && layers.is_some()) {
            jobs.push(i);
        }
    }
    if jobs.len() < 2 {
        return Ok(HashMap::new());
    }
    for o in oci {
        fsx::makedirs(&root.join("oci").join(&o.svc))?;
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(HashMap::new());
    std::thread::scope(|s| {
        for _ in 0..jobs.len().min(4) {
            s.spawn(|| loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&i) = jobs.get(k) else { break };
                let o = &oci[i];
                let scratch = tmpdir.join(format!("early-{i}"));
                let r = (|| -> R<Tree> {
                    fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
                    let mut t = Tree::new(root.join("oci").join(&o.svc))?;
                    unpack(o, &mut t, &scratch, busybox, hosts, None)?;
                    fs::remove_dir_all(&scratch).map_err(|e| e.to_string())?;
                    Ok(t)
                })();
                done.lock().unwrap_or_else(|e| e.into_inner()).insert(i, r);
            });
        }
    });
    Ok(done.into_inner().unwrap_or_else(|e| e.into_inner()))
}

/// `stage` with `writable:` layers and `tls:` trust. `layers`: the staged data partition, where
/// an x86_64 build puts the tree of every `writable: true` service (at `.hydo/layers/<svc>`, with
/// its .done file; the root keeps an empty `/oci/<svc>` to bind it on); None (arm64) keeps every
/// tree in the root, and the launcher copies it to the data disk. Returns the owners and modes
/// under R/oci and under the data partition.
#[allow(clippy::too_many_arguments)]
pub fn stage_with(
    oci: &mut [OciService],
    root: &Path,
    busybox: &Path,
    tmpdir: &Path,
    netns: bool,
    share: bool,
    layers: Option<&Path>,
    tls: Option<&TlsTrust>,
    mut cache: Option<&mut LayerCache>,
    io: &mut Io,
) -> Result<(Metas, Metas), Fail> {
    let mut lmeta: HashMap<String, MetaEntry> = HashMap::new();
    if oci.is_empty() {
        return Ok((HashMap::new(), lmeta));
    }
    let mut meta: HashMap<String, MetaEntry> = HashMap::new();
    meta.insert("oci".into(), (S_IFDIR, 0o755, 0, 0));
    fsx::makedirs(&root.join("oci"))?;
    if tmpdir.is_dir() {
        fs::remove_dir_all(tmpdir).map_err(|e| io_fail("cannot remove", tmpdir, e))?;
    }
    fsx::makedirs(tmpdir)?;
    // the trees unpacked so far: (config digest, when other services may share the tree; the
    // service that owns it; the tree; the bundle `tls:` trusts in it)
    let mut trees: Vec<(Option<String>, String, Tree, Option<String>)> = Vec::new();
    let hosts = match tls {
        None => HOSTS.to_string(),
        Some(tt) => format!("{HOSTS}{}", tt.host_lines),
    };
    let mut early = if cache.is_none() {
        unpack_early(oci, root, busybox, tmpdir, share, layers, &hosts)?
    } else {
        HashMap::new()
    };
    let unpacked: std::collections::HashSet<usize> = early.keys().copied().collect();
    for (i, o) in oci.iter_mut().enumerate() {
        let svc = o.svc.clone();
        let wrap = |e: String| Fail::Manifest(format!("service {svc}, image {}: {e}", o.path));
        // a writable service's tree is its own layer: it neither shares a tree nor is shared
        let shared = if share && !o.own_tree() {
            trees
                .iter()
                .position(|x| x.0.as_deref() == Some(o.tree_key().as_str()))
        } else {
            None
        };
        let in_layer = o.writable && layers.is_some();
        let ti = match shared {
            Some(i) => {
                let d = root.join("oci").join(&o.svc);
                fsx::makedirs(&d)?;
                meta.insert(format!("oci/{}", o.svc), (S_IFDIR, 0o755, 0, 0));
                i
            }
            None => {
                let tree_root = match layers {
                    Some(l) if o.writable => {
                        // the root keeps an empty directory for the bind
                        fsx::makedirs(&root.join("oci").join(&o.svc))?;
                        l.join(".hydo/layers").join(&o.svc)
                    }
                    _ => root.join("oci").join(&o.svc),
                };
                let t = match early.remove(&i) {
                    Some(t) => t.map_err(wrap)?,
                    None => Tree::new(tree_root).map_err(wrap)?,
                };
                trees.push((
                    (!o.own_tree()).then(|| o.tree_key()),
                    o.svc.clone(),
                    t,
                    None,
                ));
                trees.len() - 1
            }
        };
        let owner = trees[ti].1.clone();
        let (_, _, t, bundle) = &mut trees[ti];
        let res = (|| -> R<String> {
            if shared.is_none() {
                if !unpacked.contains(&i) {
                    unpack(o, t, tmpdir, busybox, &hosts, cache.as_deref_mut())?;
                }
                if let Some(tt) = tls {
                    *bundle = Some(trust_image(t, tt)?);
                }
            }
            if let Some(b) = bundle.as_deref() {
                trust_env(b, &mut o.env);
            }
            let home = t.home_of(&o.user);
            o.nameless_uid = t.nameless_uid(&o.user);
            // Milestone 495 (tentative number): `owner: user` in the numbers of the service's
            // user, which the guest's busybox `chown` needs (the guest does not know the image's
            // names)
            let root_group = hydo_image::defaults(hydo_image::EPOCH, "x86_64").oci_uid_root_group;
            for mt in o.mounts.iter_mut() {
                if mt.owner.as_deref() == Some("user") {
                    mt.owner = Some(t.owner_of(&o.user, root_group)?);
                }
            }
            let big = bytes_over(&t.abs(home.trim_start_matches('/')), HOME_COPY_MAX);
            let overlay = hydo_image::defaults(hydo_image::EPOCH, "x86_64").oci_tmpfs_overlay;
            resolve_home(&mut o.mounts, &home, big, overlay);
            for mt in o.mounts.iter_mut() {
                if under_binds(&mt.dst) {
                    continue;
                }
                let comps = Tree::parts(&mt.dst)?;
                let d = t
                    .resolve_dir(&comps[..comps.len() - 1], true)?
                    .unwrap_or_default();
                let mut rv = d.clone();
                rv.push(comps[comps.len() - 1].clone());
                let mut rel = rjoin(&rv);
                let is_file = mt
                    .src
                    .as_ref()
                    .filter(|s| !s.is_empty())
                    .is_some_and(|s| root.join(s.trim_start_matches('/')).is_file());
                if is_link(&t.abs(&rel)) {
                    if is_file {
                        return Err(format!(
                            "mounts: dst {} is a symlink in the image; give the path it points to",
                            mt.dst
                        ));
                    }
                    rel = rjoin(&t.resolve_dir(&rv, true)?.unwrap_or_default());
                } else if !lexists(&t.abs(&rel)) {
                    if is_file {
                        t.put_file(&rel, b"", 0o644)?;
                    } else {
                        t.ensure_dir(&rel, 0o755)?;
                    }
                }
                mt.dst = format!("/{rel}");
            }
            Ok(t.home_of(&o.user))
        })();
        let home =
            res.map_err(|e| Fail::Manifest(format!("service {}, image {}: {e}", o.svc, o.path)))?;
        if in_layer {
            for (k, v) in &t.meta {
                let key = if k.is_empty() {
                    format!(".hydo/layers/{}", o.svc)
                } else {
                    format!(".hydo/layers/{}/{k}", o.svc)
                };
                lmeta.insert(key, *v);
            }
            lmeta.insert(".hydo".into(), (S_IFDIR, 0o755, 0, 0));
            lmeta.insert(".hydo/layers".into(), (S_IFDIR, 0o755, 0, 0));
            let done = format!(".hydo/layers/{}.done", o.svc);
            if let Some(l) = layers {
                fsx::write_text(&l.join(&done), "")?;
            }
            lmeta.insert(done, (S_IFREG, 0o644, 0, 0));
            meta.insert(format!("oci/{}", o.svc), (S_IFDIR, 0o755, 0, 0));
        } else {
            // the tree's entries under its owner's path (a sharing service adds its mount points)
            for (k, v) in &t.meta {
                let key = if k.is_empty() {
                    format!("oci/{owner}")
                } else {
                    format!("oci/{owner}/{k}")
                };
                meta.insert(key, *v);
            }
        }
        // Milestones 317 and 331: the launcher of the fingerprint epoch this hydo builds at
        let (run, ex) = scripts(o, &home, shared.map(|_| owner.as_str()), hydo_image::EPOCH);
        let d = root.join("etc/hydo/oci").join(&o.svc);
        fsx::makedirs(&d)?;
        for (n, c) in [("run", &run), ("exec", &ex)] {
            fsx::write_text(&d.join(n), c)?;
            fsx::chmod(&d.join(n), 0o755)?;
        }
        let cfg = o.img.config_section();
        let mut ic = Map::new();
        for k in ["Entrypoint", "Cmd", "Env", "WorkingDir", "User"] {
            ic.insert(k.into(), cfg.get(k).cloned().unwrap_or(Value::Null));
        }
        let mut eff = Map::new();
        eff.insert("command".into(), Value::String(o.final_cmd.clone()));
        eff.insert(
            "env".into(),
            Value::Array(
                o.env
                    .iter()
                    .map(|(k, v)| {
                        Value::Array(vec![Value::String(k.clone()), Value::String(v.clone())])
                    })
                    .collect(),
            ),
        );
        eff.insert("workdir".into(), Value::String(o.workdir.clone()));
        eff.insert("user".into(), Value::String(o.user.clone()));
        if !o.mounts.is_empty() {
            eff.insert("mounts".into(), mounts_json(&o.mounts));
        }
        let mut rec = Map::new();
        rec.insert("service".into(), Value::String(o.service.clone()));
        if let Some(v) = &o.version {
            rec.insert("version".into(), Value::String(v.clone()));
        }
        rec.insert(
            "source".into(),
            Value::String(py::basename(o.path.trim_end_matches('/'))),
        );
        rec.insert(
            "ref_names".into(),
            Value::Array(o.img.ref_names.iter().cloned().map(Value::String).collect()),
        );
        rec.insert(
            "manifest_digest".into(),
            o.img
                .manifest_digest
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        rec.insert(
            "config_digest".into(),
            Value::String(o.img.config_digest.clone()),
        );
        rec.insert(
            "architecture".into(),
            o.img
                .config
                .get("architecture")
                .cloned()
                .unwrap_or(Value::Null),
        );
        rec.insert("layers".into(), Value::Array(o.img.diff_ids.clone()));
        rec.insert("image_config".into(), Value::Object(ic));
        rec.insert("effective".into(), Value::Object(eff));
        rec.insert("skipped_special_files".into(), Value::from(t.skipped));
        if !t.odd_names.is_empty() {
            // only when there are any: the record of every image built before stays the same
            rec.insert(
                "skipped_names".into(),
                Value::Array(t.odd_names.iter().cloned().map(Value::String).collect()),
            );
        }
        if shared.is_some() {
            rec.insert("shares_tree_of".into(), Value::String(owner.clone()));
        }
        fsx::write_text(
            &d.join("image.json"),
            &(pyjson::dumps_indent1_sorted(&Value::Object(rec)) + "\n"),
        )?;
        if o.overlay {
            outln(
                io,
                &format!(
                    "hydo-build: service {} is writable: an overlay on its tree, with the changes in {} on the data disk",
                    o.svc,
                    upper_dir(&o.svc)
                ),
            );
        }
        if o.writable {
            outln(
                io,
                &format!(
                    "hydo-build: service {} is writable: its layer is {} on the data disk{}",
                    o.svc,
                    layer_dir(&o.svc),
                    if in_layer {
                        " (the image's tree is put there)"
                    } else {
                        " (copied there at the first start)"
                    }
                ),
            );
        }
        if shared.is_some() {
            outln(
                io,
                &format!(
                    "hydo-build: image {} -> /oci/{} (the tree of /oci/{owner}, root.share_images)",
                    head(&o.img.config_digest, 19),
                    o.svc
                ),
            );
            continue;
        }
        let mut skipped = if t.skipped > 0 {
            format!(", {} device entries skipped", t.skipped)
        } else {
            String::new()
        };
        if !t.odd_names.is_empty() {
            skipped.push_str(&format!(
                ", {} entries with a quote, backslash or newline in the name skipped ({})",
                t.odd_names.len(),
                t.odd_names[0]
            ));
        }
        outln(
            io,
            &format!(
                "hydo-build: image {} -> /oci/{} ({} layers, {} entries{skipped})",
                head(&o.img.config_digest, 19),
                o.svc,
                o.img.layers.len(),
                t.meta.len()
            ),
        );
    }
    let uts = oci.iter().any(|o| o.uts);
    let hb = root.join("bin/hydo-oci");
    fsx::write_text(
        &hb,
        &if oci.iter().any(|o| o.versioned) {
            hydo_oci_versions(netns, uts)
        } else if netns {
            hydo_oci_netns(uts)
        } else {
            HYDO_OCI.to_string()
        },
    )?;
    fsx::chmod(&hb, 0o755)?;
    fs::remove_dir_all(tmpdir).map_err(|e| io_fail("cannot remove", tmpdir, e))?;
    Ok((meta, lmeta))
}

/// A file of the image by its path, symlinks followed inside the image ("" when missing).
fn image_file(t: &mut Tree, rel: &str) -> R<Option<String>> {
    let mut rel = rel.to_string();
    for _ in 0..40 {
        let comps: Vec<String> = rel
            .split('/')
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect();
        let Some((last, dirs)) = comps.split_last() else {
            return Ok(None);
        };
        let Some(mut d) = t.resolve_dir(dirs, false)? else {
            return Ok(None);
        };
        if last == ".." || last == "." {
            return Ok(None);
        }
        d.push(last.clone());
        let r = rjoin(&d);
        let p = t.abs(&r);
        if is_link(&p) {
            let tg = fs::read_link(&p).map_err(|e| e.to_string())?;
            let tg = tg.to_string_lossy().into_owned();
            d.pop();
            rel = if tg.starts_with('/') {
                tg
            } else {
                format!("{}/{tg}", rjoin(&d))
            };
            continue;
        }
        return Ok(p.is_file().then_some(r));
    }
    Err(format!("symlink loop at {rel}"))
}

/// `tls:`: the CA into the image's system bundles (each real file once; made at the Debian path
/// if the image has none) and its own copy at /.hydo/tls-ca.pem. Returns the bundle the trust
/// variables name ([`trust_env`]).
fn trust_image(t: &mut Tree, tt: &TlsTrust) -> R<String> {
    t.put_file(
        crate::tls::IMAGE_CA.trim_start_matches('/'),
        tt.ca_pem.as_bytes(),
        0o644,
    )?;
    let mut done: Vec<String> = Vec::new();
    for b in crate::tls::BUNDLES {
        if let Some(r) = image_file(t, b)? {
            if !done.contains(&r) {
                crate::tls::append_pem(&t.root, &t.abs(&r), &tt.ca_pem).map_err(|e| e.message())?;
                done.push(r);
            }
        }
    }
    // where the distributions' own tools look when an entrypoint rebuilds the bundle
    // (update-ca-certificates on Debian and Alpine, update-ca-trust on RHEL), so a rebuild keeps it
    for (dir, file) in crate::tls::ANCHORS {
        if t.resolve_dir(&Tree::parts(dir)?, false)?.is_some() {
            t.put_file(&format!("{dir}/{file}"), tt.ca_pem.as_bytes(), 0o644)?;
        }
    }
    Ok(match done.first() {
        Some(r) => format!("/{r}"),
        None => {
            let r = crate::tls::BUNDLE.trim_start_matches('/');
            t.put_file(r, tt.ca_pem.as_bytes(), 0o644)?;
            crate::tls::BUNDLE.to_string()
        }
    })
}

/// `tls:`: the trust variables in a service's environment unless the image or the manifest sets
/// them (`bundle`: what [`trust_image`] returned for the service's tree).
fn trust_env(bundle: &str, env: &mut Vec<(String, String)>) {
    for (k, v) in crate::tls::env(crate::tls::IMAGE_CA, bundle) {
        if !env.iter().any(|(n, _)| n == k) {
            env.push((k.to_string(), v));
        }
    }
}

/// The cpio writer's view of the meta (arm64).
pub fn cpio_meta(meta: &HashMap<String, MetaEntry>) -> Meta {
    meta.iter()
        .map(|(k, (kind, mode, uid, gid))| {
            (k.clone(), (*kind, *mode as u32, *uid as u32, *gid as u32))
        })
        .collect()
}

/// `fix_ext4(meta, T, img, FAKE_TS)`: the image files' real owners and modes into the ext4 root
/// with debugfs (the building user cannot chown), under the frozen clock. The file system starts
/// `at` bytes into `img` (Milestone 453, tentative number: a partition of the disk file).
pub fn fix_ext4(
    meta: &HashMap<String, MetaEntry>,
    debugfs: &hydo_config::build::Input,
    mke2fs: &str,
    faketime: &str,
    img: &Path,
    at: u64,
    io: &mut Io,
) -> Result<(), Fail> {
    if meta.is_empty() {
        return Ok(());
    }
    let dbg = debugfs.nonempty().map(PathBuf::from).unwrap_or_else(|| {
        Path::new(mke2fs)
            .parent()
            .unwrap_or(Path::new(""))
            .join("debugfs")
    });
    if !dbg.is_file() {
        return Err(Fail::Exit(format!(
            "hydo-build: debugfs not found at {} (set HYDO_DEBUGFS)",
            dbg.display()
        )));
    }
    let mut keys: Vec<&String> = meta.keys().collect();
    keys.sort();
    let mut lines = Vec::new();
    for rel in keys {
        let (kind, mode, uid, gid) = meta[rel];
        let p = format!("\"/{rel}\"");
        if kind == S_IFIFO {
            // the tree's empty file in a FIFO's place (Milestone 316): a FIFO inode instead.
            // debugfs's mknod takes a name in its working directory, not a path.
            let (dir, base) = rel.rsplit_once('/').unwrap_or(("", rel.as_str()));
            lines.push(format!("rm {p}"));
            lines.push(format!("cd \"/{dir}\""));
            lines.push(format!("mknod \"{base}\" p"));
            lines.push("cd /".into());
        }
        if kind != S_IFLNK {
            lines.push(format!("sif {p} mode 0{:o}", kind as i64 | mode));
        }
        lines.push(format!("sif {p} uid {uid}"));
        lines.push(format!("sif {p} gid {gid}"));
    }
    let cmdf = PathBuf::from(format!("{}.debugfs", img.display()));
    fsx::write_text(&cmdf, &(lines.join("\n") + "\n"))?;
    let r = crate::image::without_sync_waits(&mut std::process::Command::new(faketime))
        .arg(crate::image::FAKE_TS)
        .arg(&dbg)
        .arg("-w")
        .arg("-f")
        .arg(&cmdf)
        .arg(crate::image::device(img, at))
        .env("TZ", crate::image::FAKE_TZ)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output();
    let _ = fs::remove_file(&cmdf);
    let r = r.map_err(|e| {
        Fail::Exit(format!(
            "hydo-build: debugfs owner/mode pass failed:\n  {e}"
        ))
    })?;
    let errs: Vec<String> = String::from_utf8_lossy(&r.stderr)
        .lines()
        .filter(|x| !x.trim().is_empty() && !x.starts_with("debugfs "))
        .map(str::to_string)
        .collect();
    if !r.status.success() || !errs.is_empty() {
        return Err(Fail::Exit(format!(
            "hydo-build: debugfs owner/mode pass failed:\n  {}",
            errs.iter()
                .take(10)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n  ")
        )));
    }
    outln(
        io,
        &format!(
            "hydo-build: image file owners and modes written ({} entries)",
            meta.len()
        ),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Milestone 456 (tentative number): the answers come in the items' order, and the first
    /// error in that order wins, whichever thread finishes first.
    #[test]
    fn parallel_answers_keep_their_order() {
        let items: Vec<u64> = (0..37).collect();
        let got = parallel_in_order(&items, |x| {
            std::thread::sleep(std::time::Duration::from_millis(37 - x));
            Ok(x * 2)
        })
        .unwrap();
        assert_eq!(got, items.iter().map(|x| x * 2).collect::<Vec<_>>());
        let err = parallel_in_order(&items, |x| match x {
            30 => Err("thirty".to_string()),
            5 => {
                std::thread::sleep(std::time::Duration::from_millis(50));
                Err("five".to_string())
            }
            x => Ok(*x),
        });
        assert_eq!(err.unwrap_err(), "five");
        assert!(parallel_in_order(&Vec::<u64>::new(), |x| Ok(*x))
            .unwrap()
            .is_empty());
    }

    /// Milestone 427: `dst: "~"` takes the user's home, before the mounts below it, and goes away
    /// on the root, on a guest path, or on or below another mount.
    #[test]
    fn the_home_mount_takes_the_users_home() {
        let mk = |d: &str| Mount {
            dst: d.into(),
            src: None,
            tmpfs: true,
            copy_up: true,
            size: None,
            owner: None,
            overlay_only: false,
        };
        let dsts = |v: &[Mount]| v.iter().map(|m| m.dst.clone()).collect::<Vec<_>>();
        let mut v = vec![mk("/run"), mk("~"), mk("/var/lib/pg/data")];
        resolve_home(&mut v, "/var/lib/pg", false, false);
        assert_eq!(dsts(&v), ["/run", "/var/lib/pg", "/var/lib/pg/data"]);
        let mut v = vec![mk("/run"), mk("/var/lib/pg/data"), mk("~")];
        resolve_home(&mut v, "/var/lib/pg/", false, false);
        assert_eq!(dsts(&v), ["/run", "/var/lib/pg", "/var/lib/pg/data"]);
        for home in ["/", "/tmp/x", "/data", "/run/u", "/home/node/../.."] {
            let mut v = vec![mk("/run"), mk("~")];
            resolve_home(&mut v, home, false, false);
            assert_eq!(dsts(&v), ["/run"], "{home}");
        }
        let mut v = vec![mk("~"), mk("/home/node")];
        resolve_home(&mut v, "/home/node", false, false);
        assert_eq!(dsts(&v), ["/home/node"]);
        let mut v = vec![mk("/run"), mk("~"), mk("/mattermost/data")];
        resolve_home(&mut v, "/mattermost", true, false);
        assert_eq!(dsts(&v), ["/run", "/mattermost/data"]);
        // Milestone 543 (tentative number): from the epoch 10 a big home keeps its mount, for
        // an overlay only
        let mut v = vec![mk("/run"), mk("~"), mk("/mattermost/data")];
        resolve_home(&mut v, "/mattermost", true, true);
        assert_eq!(dsts(&v), ["/run", "/mattermost", "/mattermost/data"]);
        assert!(v[1].overlay_only && !v[0].overlay_only);
        let mut v = vec![mk("~")];
        resolve_home(&mut v, "/home/node", false, true);
        assert!(!v[0].overlay_only);
        let d = std::env::temp_dir().join(format!("hydo-home-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("a/b")).unwrap();
        fs::write(d.join("a/b/f"), vec![0u8; 3000]).unwrap();
        fs::write(d.join("g"), vec![0u8; 3000]).unwrap();
        assert!(bytes_over(&d, 5000) && !bytes_over(&d, 6000) && !bytes_over(&d.join("x"), 0));
        let _ = fs::remove_dir_all(&d);
    }

    /// A readiness command that runs, through hydo-oci, a program its image lacks is named;
    /// one whose program is there (on the image's PATH, or by its path) is not.
    #[test]
    fn ready_commands_with_a_program_the_image_lacks_are_named() {
        let root = std::env::temp_dir().join(format!("hydo-ready-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("oci/primary/bin")).unwrap();
        fs::write(root.join("oci/primary/bin/wget"), b"").unwrap();
        fs::create_dir_all(root.join("oci/primary/opt/x")).unwrap();
        fs::write(root.join("oci/primary/opt/x/probe"), b"").unwrap();
        let m = json!({"services": [
            {"name": "primary", "ready": "timeout 2 hydo-oci primary curl -fsS http://localhost:8080/health"},
            {"name": "a", "ready": "timeout 2 hydo-oci primary wget -q -O- http://localhost:8080/"},
            {"name": "b", "ready": "hydo-oci primary /opt/x/probe"},
            {"name": "c", "ready": "hydo-oci primary \"$X\""},
            {"name": "d", "ready": "redis-cli ping"},
            {"name": "e", "ready": "hydo-oci other curl x"}
        ]});
        let paths = vec![(
            "primary".to_string(),
            DEFAULT_PATH.to_string(),
            root.join("oci").join("primary"),
        )];
        let w = ready_warnings_in(&paths, &m);
        let _ = fs::remove_dir_all(&root);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].starts_with(
                "services: primary: ready: runs curl inside the image of primary (hydo-oci), and \
                 that image has no curl"
            ),
            "{}",
            w[0]
        );
    }

    /// M203: an image with the glibc 2.28 of Red Hat Enterprise Linux 8's family is named when the
    /// manifest has guest.cpu: v3 and guest.cpu_cache: false; without the key (on by default
    /// since M204), with it on, at v2, or for another glibc or distribution, nothing is said.
    #[test]
    fn rhel8_glibc_without_the_cache_leaves_is_named() {
        let root = std::env::temp_dir().join(format!("hydo-cpucache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (svc, libc, redhat) in [
            ("alma", "usr/lib64/libc-2.28.so", true),
            ("buster", "lib/x86_64-linux-gnu/libc-2.28.so", false),
            ("rocky9", "usr/lib64/libc.so.6", true),
        ] {
            let t = root.join("oci").join(svc);
            fs::create_dir_all(t.join(Path::new(libc).parent().unwrap())).unwrap();
            fs::write(t.join(libc), b"").unwrap();
            if redhat {
                fs::create_dir_all(t.join("etc")).unwrap();
                fs::write(t.join("etc/redhat-release"), b"").unwrap();
            }
        }
        let paths: Vec<_> = ["alma", "buster", "rocky9"]
            .iter()
            .map(|s| {
                (
                    s.to_string(),
                    DEFAULT_PATH.to_string(),
                    root.join("oci").join(s),
                )
            })
            .collect();
        let off = json!({"guest": {"cpu": "v3", "cpu_cache": false}});
        let w = cpu_cache_warnings_in(&paths, &off);
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].starts_with(
                "services: alma: its image has the glibc 2.28 of Red Hat Enterprise Linux 8's \
                 family (/usr/lib64/libc-2.28.so)"
            ),
            "{}",
            w[0]
        );
        assert!(w[0].contains("remove guest.cpu_cache: false"), "{}", w[0]);
        let on = json!({"guest": {"cpu": "v3", "cpu_cache": true}});
        assert!(cpu_cache_warnings_in(&paths, &on).is_empty());
        let absent = json!({"guest": {"cpu": "v3"}});
        assert!(
            cpu_cache_warnings_in(&paths, &absent).is_empty(),
            "on by default (M204)"
        );
        assert!(
            cpu_cache_warnings_in(&paths, &json!({})).is_empty(),
            "v2 copies work"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// Milestone 527 (tentative number): a later layer that writes a file again, or puts a file
    /// where a folder was, leaves the tree's entries as before; only a folder's removal drops
    /// the entries below it.
    #[test]
    fn a_layer_that_writes_the_files_again_keeps_the_entries() {
        let root = std::env::temp_dir().join(format!("hydo-rewrite-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut t = Tree::new(root.join("tree")).unwrap();
        let tarp = root.join("empty.tar");
        fs::write(&tarp, b"").unwrap();
        let mut tarf = File::open(&tarp).unwrap();
        let m = |name: &str, kind: u8, uid: i64| Member {
            name: name.into(),
            kind,
            mode: 0o644,
            uid,
            gid: 0,
            size: 0,
            linkname: String::new(),
            offset_data: 0,
        };
        for n in ["app/a", "app/b", "app/d/x", "appx"] {
            t.add(Some(&mut tarf), &m(n, b'0', 0), Blob::None).unwrap();
        }
        // the second layer: `chown -R 1000 app` writes app/a again, and app/d becomes a file
        t.add(Some(&mut tarf), &m("app/a", b'0', 1000), Blob::None)
            .unwrap();
        t.add(Some(&mut tarf), &m("app/d", b'0', 1000), Blob::None)
            .unwrap();
        let mut keys: Vec<_> = t.meta.keys().cloned().collect();
        keys.sort();
        // "" is the root, which Tree::new names
        assert_eq!(keys, ["", "app", "app/a", "app/b", "app/d", "appx"]);
        assert_eq!(t.meta["app/a"].2, 1000);
        assert_eq!(t.meta["app/d"], (S_IFREG, 0o644, 1000, 0));
        assert_eq!(t.meta["app/b"].2, 0);
        let _ = fs::remove_dir_all(&root);
    }

    /// The refusals of hydo_oci._mounts that test_hydo_compose.py's test_validation checked
    /// (deleted with the Python in M107): its eight cases with hydo_oci's messages.
    #[test]
    fn layer_entries_with_a_backslash_or_quote_are_left_out() {
        let root = std::env::temp_dir().join(format!("hydo-oddnames-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut t = Tree::new(root.join("tree")).unwrap();
        let tarp = root.join("empty.tar");
        fs::write(&tarp, b"").unwrap();
        let mut tarf = File::open(&tarp).unwrap();
        let m = |name: &str, kind: u8, link: &str| Member {
            name: name.into(),
            kind,
            mode: 0o644,
            uid: 0,
            gid: 0,
            size: 0,
            linkname: link.into(),
            offset_data: 0,
        };
        // Ubuntu's systemd unit names escape a dash as \x2d
        t.add(
            Some(&mut tarf),
            &m("etc/sys\\x2dslice", b'0', ""),
            Blob::None,
        )
        .unwrap();
        t.add(Some(&mut tarf), &m("etc/a\"b", b'0', ""), Blob::None)
            .unwrap();
        t.add(
            Some(&mut tarf),
            &m("etc/link", b'2', "sys\\x2dslice"),
            Blob::None,
        )
        .unwrap();
        t.add(Some(&mut tarf), &m("etc/ok", b'0', ""), Blob::None)
            .unwrap();
        t.whiteout("etc/.wh.sys\\x2dslice").unwrap();
        assert_eq!(t.odd_names, ["etc/sys\\x2dslice", "etc/a\"b", "etc/link"]);
        assert!(t.meta.contains_key("etc/ok"));
        assert!(!root.join("tree/etc/link").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn mounts_refusals() {
        assert!(mounts_of(None, "s").unwrap().is_empty());
        let w = "s: mounts[0]";
        let rule = "(letters, digits and ._@+=,:/- only)";
        let home = ", or \"~\" (the user's home) for a tmpfs";
        let not = "an absolute path other than / /proc /sys /dev /data";
        let cases = [
            (
                json!([{"dst": "/x"}]),
                format!("{w}: give exactly one of src: (a guest path) and tmpfs: true"),
            ),
            (
                json!([{"src": "/a", "tmpfs": true, "dst": "/x"}]),
                format!("{w}: give exactly one of src: (a guest path) and tmpfs: true"),
            ),
            (
                json!([{"src": "/a", "dst": "/"}]),
                format!("{w}: dst '/': {not} {rule}{home}"),
            ),
            (
                json!([{"src": "/a", "dst": "~"}]),
                format!("{w}: dst '~': {not} {rule}{home}"),
            ),
            (
                json!([{"src": "/a", "dst": "/data"}]),
                format!("{w}: dst '/data': {not} {rule}{home}"),
            ),
            (
                json!([{"src": "/a", "dst": "rel"}]),
                format!("{w}: dst 'rel': {not} {rule}{home}"),
            ),
            (
                json!([{"src": "/a b", "dst": "/x"}]),
                format!("{w}: src '/a b': an absolute guest path {rule}"),
            ),
            (
                json!([{"src": "/a", "dst": "/x", "size": "1m"}]),
                format!("{w}: size: only with tmpfs: true, e.g. 64m"),
            ),
            (
                json!([{"src": "/a", "dst": "/x", "bogus": 1}]),
                format!(
                    "{w}: unknown field(s) bogus (known: copy_up, dst, owner, size, src, tmpfs)"
                ),
            ),
        ];
        for (v, want) in cases {
            match mounts_of(Some(v.clone()), "s") {
                Err(Fail::Manifest(got)) => assert_eq!(got, want, "{v}"),
                Err(e) => panic!("{v}: not a manifest refusal: {}", e.message()),
                Ok(_) => panic!("{v}: accepted"),
            }
        }
    }

    /// A data-disk directory on /data (each node of a cluster with its own Compose volume on
    /// /data): accepted without copy_up, refused for any other source, mounted once per boot
    /// over the data disk's own bind without the `hmnt` test (which that bind always passes).
    #[test]
    fn a_data_disk_directory_on_data() {
        let w = "s: mounts[0]";
        let ok = mounts_of(
            Some(json!([{"src": "/data/vol/n1-data", "dst": "/data"}])),
            "s",
        )
        .unwrap_or_else(|e| panic!("refused: {}", e.message()));
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].dst, "/data");
        let refused = [
            (
                json!([{"src": "/data", "dst": "/data"}]),
                format!("{w}: dst '/data': an absolute path other than / /proc /sys /dev /data (letters, digits and ._@+=,:/- only), or \"~\" (the user's home) for a tmpfs"),
            ),
            (
                json!([{"src": "/data/../etc", "dst": "/data"}]),
                format!("{w}: dst '/data': an absolute path other than / /proc /sys /dev /data (letters, digits and ._@+=,:/- only), or \"~\" (the user's home) for a tmpfs"),
            ),
            (
                json!([{"tmpfs": true, "dst": "/data"}]),
                format!("{w}: dst '/data': an absolute path other than / /proc /sys /dev /data (letters, digits and ._@+=,:/- only), or \"~\" (the user's home) for a tmpfs"),
            ),
        ];
        for (v, want) in refused {
            match mounts_of(Some(v.clone()), "s") {
                Err(Fail::Manifest(got)) => assert_eq!(got, want, "{v}"),
                Err(e) => panic!("{v}: not a manifest refusal: {}", e.message()),
                Ok(_) => panic!("{v}: accepted"),
            }
        }
        let lines = mount_lines_of("n1", &ok);
        assert!(
            lines.contains(
                "    $BB mkdir -p /data/vol/n1-data && $BB mount --bind /data/vol/n1-data $R/data || exit 125\n"
            ),
            "{lines}"
        );
        assert!(!lines.contains("hmnt $R/data"), "{lines}");
    }

    /// Milestone 503 (tentative number): copy_up on /data keeps the image's own /data when it
    /// holds files, from a bind of the service's root without its mounts (an image that keeps its
    /// program in its working folder /data); an empty one takes the data disk's folder.
    #[test]
    fn copy_up_on_data_keeps_the_images_files() {
        let ok = mounts_of(
            Some(json!([{"src": "/data/vol/anon-app-data", "dst": "/data", "copy_up": true}])),
            "s",
        )
        .unwrap_or_else(|e| panic!("refused: {}", e.message()));
        assert!(ok[0].copy_up);
        let lines = mount_lines_of("app", &ok);
        let want = "    $BB mkdir -p /tmp/hydo/oci-img/app\n    if $BB mount --bind $R /tmp/hydo/oci-img/app && [ -n \"$($BB ls -A /tmp/hydo/oci-img/app/data 2>/dev/null)\" ]; then\n      $BB mount --bind /tmp/hydo/oci-img/app/data $R/data || exit 125\n      $BB umount /tmp/hydo/oci-img/app\n    else\n      $BB umount /tmp/hydo/oci-img/app 2>/dev/null\n      $BB mkdir -p /data/vol/anon-app-data && $BB mount --bind /data/vol/anon-app-data $R/data || exit 125\n    fi\n";
        assert!(lines.contains(want), "{lines}");
    }

    /// An image service like PostgreSQL's after `hydo compose` (open item 162): a /run tmpfs
    /// with copy_up, Compose's shm_size as a tmpfs on /dev/shm, a seed folder and a volume.
    fn postgres_like() -> OciService {
        let mounts = mounts_of(
            Some(json!([
                {"tmpfs": true, "dst": "/run", "copy_up": true},
                {"tmpfs": true, "dst": "/dev/shm", "size": "64m"},
                {"src": "/etc/seed", "dst": "/docker-entrypoint-initdb.d"},
                {"src": "/data/vol/pgdata", "dst": "/var/lib/postgresql/data", "copy_up": true}
            ])),
            "db",
        )
        .unwrap_or_else(|e| panic!("refused: {}", e.message()));
        OciService {
            svc: "db".into(),
            service: "db".into(),
            version: None,
            versioned: false,
            path: String::new(),
            img: Image {
                path: String::new(),
                src: Source::Dir(PathBuf::new()),
                manifest_digest: None,
                config_digest: "sha256:0".into(),
                config: Value::Null,
                layers: Vec::new(),
                ref_names: Vec::new(),
                diff_ids: Vec::new(),
                members: std::sync::OnceLock::new(),
            },
            final_cmd: "postgres".into(),
            env: Vec::new(),
            workdir: "/".into(),
            user: String::new(),
            mounts,
            writable: false,
            overlay: false,
            drop: Vec::new(),
            own_parent: None,
            pid_namespace: false,
            resolv_conf: None,
            ready_as_user: None,
            hostname_env: None,
            own_name: None,
            uts: false,
            nameless_uid: false,
        }
    }

    /// Milestone 428: from the fingerprint epoch 8 (or with `own_parent: true`) the program
    /// starts under its own parent process, as the service's user, with the program's words as
    /// the parent's arguments; `own_parent: false` keeps the program the launcher's last `exec`.
    #[test]
    fn the_program_gets_its_own_parent_from_epoch_8_or_by_its_key() {
        let mut o = postgres_like();
        o.user = "authentik".into();
        o.final_cmd = "'gunicorn' '-c' 'conf.py'".into();
        let tail = |exec: &str| {
            shq(&format!(
                "cd '/' || exit 127; exec /.hydo/busybox chpst -u 'authentik' {exec}'gunicorn' '-c' 'conf.py'"
            ))
        };
        let parent = tail(&format!(
            "/.hydo/busybox hush -c {} hydo-parent ",
            shq(PARENT)
        ));
        let plain = tail("");
        for (epoch, key, want) in [
            (7, None, false),
            (8, None, true),
            (7, Some(true), true),
            (8, Some(false), false),
        ] {
            o.own_parent = key;
            let (run, ex) = scripts(&o, "/root", None, epoch);
            let what = format!("epoch {epoch}, own_parent {key:?}:\n{run}");
            assert_eq!(run.contains(&parent), want, "{what}");
            assert_eq!(run.contains(&plain), !want, "{what}");
            assert!(
                !ex.contains("hush"),
                "a helper runs its command as before: {ex}"
            );
        }
        // the parent ignores the ready signals, passes the stop signals on, and ends as the
        // program ends
        for part in [
            "trap 'kill -TERM $p 2>/dev/null' TERM",
            "trap : HUP USR1 USR2",
            "\"$@\" & p=$!",
            "kill -$((c - 128)) $$",
            "exit $c",
        ] {
            assert!(PARENT.contains(part), "{part}");
        }
    }

    /// Milestone 543 (tentative number): from the fingerprint epoch 10 a tmpfs with `copy_up`
    /// is an overlay on the image's folder when the guest kernel has overlayfs, with the folder's
    /// owner and mode on its upper layer; without overlayfs the folder is copied as before, and
    /// a full tmpfs stops the start with a message that names the folder. Before epoch 10 the
    /// launcher copies, as it did.
    #[test]
    fn a_tmpfs_with_copy_up_is_an_overlay_from_epoch_10() {
        let o = postgres_like();
        let (nine, _) = scripts(&o, "/root", None, 9);
        let (ten, ten_ex) = scripts(&o, "/root", None, 10);
        let over =
            "$BB mount -t overlay overlay -o lowerdir=$R/run,upperdir=/tmp/hydo/oci-tmpfs/db/";
        assert!(!nine.contains(over), "{nine}");
        assert!(ten.contains(over) && ten_ex.contains(over), "{ten}");
        assert!(
            nine.contains("[ -d $R/run ] && $BB cp -a $R/run/. "),
            "{nine}"
        );
        // the lines, run with stand-ins for busybox: an overlay when the kernel has one, a copy
        // without, and a full tmpfs stops with the message
        let mt = &o.mounts[o.mounts.iter().position(|m| m.dst == "/run").unwrap()];
        let lines = tmpfs_lines("db", 0, mt, "$R/run").join("\n");
        let t = std::env::temp_dir().join(format!("oci-overlay-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(t.join("img/run")).unwrap();
        let ts = t.to_string_lossy().into_owned();
        for (fs_list, cp, want_rc, want) in [
            (
                "nodev\toverlay",
                "true",
                0,
                "mount -t overlay overlay -o lowerdir=",
            ),
            ("nodev\ttmpfs", "true", 0, "mount --bind"),
            (
                "nodev\ttmpfs",
                "echo 'cp: write error: No space left on device'; false",
                125,
                "do not fit the service's tmpfs there",
            ),
        ] {
            let script = format!(
                "BB=\nR={ts}/img\nhmnt() {{ false; }}\nmount() {{ echo \"mount $*\" >> {ts}/log; }}\nmkdir() {{ :; }}\nchown() {{ :; }}\nchmod() {{ :; }}\nstat() {{ echo 755; }}\ninsmod() {{ false; }}\ngrep() {{ printf '{fs_list}\\n' | command grep \"$@\"; }}\ncp() {{ {cp}; }}\n{}\n",
                lines.replace("/proc/filesystems", "")
            );
            let _ = fs::remove_file(t.join("log"));
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg(&script)
                .output()
                .unwrap();
            let log = fs::read_to_string(t.join("log")).unwrap_or_default();
            let err = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                out.status.code(),
                Some(want_rc),
                "{fs_list}: {log}{err}\n{script}"
            );
            assert!(
                log.contains(want) || err.contains(want),
                "{fs_list}: {log}{err}"
            );
        }
        let _ = fs::remove_dir_all(&t);
        // a home too large to copy is an overlay or stays read-only, never a copy
        let mut big = mt.clone();
        big.overlay_only = true;
        let l = tmpfs_lines("db", 0, &big, "$R/home/x").join("\n");
        assert!(
            l.contains("mount -t overlay") && l.contains("stays read-only"),
            "{l}"
        );
        assert!(!l.contains("cp -a") && !l.contains("mount --bind"), "{l}");
    }

    /// Milestone 543 (tentative number): from the fingerprint epoch 10 the service's own `/tmp`
    /// starts with the files of the image's `/tmp` (Flagsmith's `/tmp/prometheus`), copied when
    /// the guest's folder is made; before, the empty folder hid them.
    #[test]
    fn the_own_tmp_starts_with_the_images_files_from_epoch_10() {
        let o = postgres_like();
        let (nine, _) = scripts(&o, "/root", None, 9);
        let (ten, ten_ex) = scripts(&o, "/root", None, 10);
        let copy = "$BB cp -a $R/tmp/. /tmp/oci/db/";
        assert!(!nine.contains(copy), "{nine}");
        assert!(ten.contains(copy) && ten_ex.contains(copy), "{ten}");
        // run the line: the image's folder and file come over, once
        let line = ten.lines().find(|l| l.contains(copy)).unwrap().to_string();
        let t = std::env::temp_dir().join(format!("oci-owntmp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(t.join("img/tmp/prometheus")).unwrap();
        fs::write(t.join("img/tmp/prometheus/a.db"), "x").unwrap();
        let ts = t.to_string_lossy().into_owned();
        let script = format!(
            "BB=\nR={ts}/img\nhmnt() {{ false; }}\nmount() {{ :; }}\n{}\n",
            line.replace("/tmp/oci/", &format!("{ts}/oci/"))
        );
        for _ in 0..2 {
            let st = std::process::Command::new("sh")
                .arg("-c")
                .arg(&script)
                .status()
                .unwrap();
            assert!(st.success(), "{script}");
        }
        assert_eq!(
            fs::read_to_string(t.join("oci/db/prometheus/a.db")).unwrap(),
            "x"
        );
        let _ = fs::remove_dir_all(&t);
    }

    /// Milestone 447 (tentative number): from the fingerprint epoch 8 a volume with `copy_up` is
    /// filled once (open item 238). The first mount that finds the image's folder fills an empty
    /// volume and leaves the mark beside it; a later mount leaves the volume as it is, also when it
    /// is empty again. Before epoch 8 every first mount of a boot filled an empty volume.
    #[test]
    fn a_volume_is_filled_once_from_epoch_8() {
        let o = postgres_like();
        let mark = "/data/vol/.pgdata.hydo-filled";
        assert_eq!(filled_mark("/data/vol/pgdata"), mark);
        assert_eq!(filled_mark("/data/vol/pgdata/"), mark);
        for (epoch, once) in [(7, false), (8, true)] {
            let (run, ex) = scripts(&o, "/root", None, epoch);
            assert_eq!(run.contains(mark), once, "epoch {epoch}:\n{run}");
            assert_eq!(ex.contains(mark), once, "epoch {epoch}:\n{ex}");
            // a tmpfs with copy_up is new at every boot and is filled as before
            assert!(
                run.contains("[ -d $R/run ] && $BB cp -a $R/run/. "),
                "{run}"
            );
        }
        // the lines run, with the system's programs and a folder of the test for the image's
        // root and the data disk; the mounts and the owner are left out
        let pg = o
            .mounts
            .iter()
            .position(|m| m.dst == "/var/lib/postgresql/data")
            .unwrap();
        for once in [false, true] {
            let t = std::env::temp_dir().join(format!("oci-fill-{}-{once}", std::process::id()));
            let _ = fs::remove_dir_all(&t);
            let img = t.join("img/var/lib/postgresql/data");
            fs::create_dir_all(&img).unwrap();
            fs::write(img.join("PG_VERSION"), "17").unwrap();
            let ts = t.to_string_lossy().into_owned();
            let lines = mount_body_of("db", std::iter::once((pg, &o.mounts[pg])), once, false)
                .join("\n")
                .replace("/data/vol", &format!("{ts}/vol"));
            let script = format!(
                "BB=\nR={ts}/img\nhmnt() {{ false; }}\nmount() {{ :; }}\nchown() {{ :; }}\nstat() {{ echo 755; }}\n{lines}\n"
            );
            let run = || {
                let st = std::process::Command::new("sh")
                    .arg("-c")
                    .arg(&script)
                    .status()
                    .unwrap();
                assert!(st.success(), "{script}");
            };
            let file = t.join("vol/pgdata/PG_VERSION");
            run();
            assert!(
                file.is_file(),
                "the first mount fills the volume:\n{script}"
            );
            assert_eq!(t.join("vol/.pgdata.hydo-filled").is_file(), once);
            // the volume is empty again (a service removed its files): only the launcher before
            // epoch 8 fills it again
            fs::remove_file(&file).unwrap();
            run();
            assert_eq!(file.is_file(), !once, "once {once}:\n{script}");
            let _ = fs::remove_dir_all(&t);
        }
    }

    /// Milestone 447 (tentative number): from the fingerprint epoch 8 a user id that the image's
    /// /etc/passwd does not name runs with the group 0, as Docker runs it (open item 229: Bitnami's
    /// images run as 1001 without a name). A named id and a name keep their own group.
    #[test]
    fn a_user_id_without_a_name_gets_the_group_0_from_epoch_8() {
        let root = std::env::temp_dir().join(format!("oci-uid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("etc")).unwrap();
        fs::write(
            root.join("etc/passwd"),
            "root:x:0:0:root:/root:/bin/sh\npostgres:x:70:70::/var/lib/postgresql:/bin/sh\n",
        )
        .unwrap();
        let t = Tree::new(root.clone()).unwrap();
        assert!(t.nameless_uid("1001"));
        assert!(!t.nameless_uid("70"));
        assert!(!t.nameless_uid("postgres"));
        assert!(!t.nameless_uid("1001:1001"));
        assert!(!t.nameless_uid(""));
        let _ = fs::remove_dir_all(&root);
        let mut o = postgres_like();
        o.user = "1001".into();
        o.ready_as_user = Some(true);
        for (epoch, nameless, want) in [(7, true, "1001"), (8, true, "1001:0"), (8, false, "1001")]
        {
            o.nameless_uid = nameless;
            let (run, ex) = scripts(&o, "/root", None, epoch);
            let chpst = format!("chpst -u '\\''{want}'\\'' ");
            assert!(run.contains(&chpst), "epoch {epoch}, {want}:\n{run}");
            // the readiness check as the service's user (Milestone 431) runs as the same
            assert!(ex.contains(&chpst), "epoch {epoch}, {want}:\n{ex}");
        }
    }

    /// Milestone 495 (tentative number): `owner: user` is the numbers of the service's user and
    /// group from the image's files, and the launcher gives a folder that is still empty, after
    /// `copy_up`, to that owner. A mount without `owner:` keeps its lines, and a wrong value or
    /// a tmpfs with `owner:` is refused.
    #[test]
    fn owner_gives_an_empty_folder_to_the_service_user() {
        let root = std::env::temp_dir().join(format!("oci-owner-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("etc")).unwrap();
        fs::write(
            root.join("etc/passwd"),
            "root:x:0:0:root:/root:/bin/sh\nvikunja:x:1000:1001::/app:/bin/sh\n",
        )
        .unwrap();
        fs::write(root.join("etc/group"), "root:x:0:\nstaff:x:50:\n").unwrap();
        let t = Tree::new(root.clone()).unwrap();
        for (user, root_group, want) in [
            ("", true, "0:0"),
            ("vikunja", true, "1000:1001"),
            ("1000", true, "1000:1001"),
            ("1234", true, "1234:0"),
            ("1234", false, "1234:1234"),
            ("vikunja:staff", true, "1000:50"),
            ("1234:7", true, "1234:7"),
        ] {
            assert_eq!(t.owner_of(user, root_group).unwrap(), want, "{user}");
        }
        assert!(t.owner_of("nobody2", true).is_err());
        assert!(t.owner_of("vikunja:nogroup", true).is_err());
        let _ = fs::remove_dir_all(&root);
        // the manifest's values
        let ok = mounts_of(
            Some(json!([
                {"src": "/data/vol/bind-db", "dst": "/db", "owner": "user"},
                {"src": "/data/vol/files", "dst": "/files", "owner": "1000:0", "copy_up": true},
                {"src": "/data/vol/n1", "dst": "/data", "owner": "1000"}
            ])),
            "app",
        )
        .unwrap_or_else(|e| panic!("refused: {}", e.message()));
        assert_eq!(ok[0].owner.as_deref(), Some("user"));
        assert!(
            ok[0].key_text().ends_with(" owner user"),
            "{}",
            ok[0].key_text()
        );
        for bad in [
            json!([{"src": "/data/vol/x", "dst": "/x", "owner": "vikunja"}]),
            json!([{"src": "/data/vol/x", "dst": "/x", "owner": "1:2:3"}]),
            json!([{"tmpfs": true, "dst": "/x", "owner": "user"}]),
        ] {
            assert!(mounts_of(Some(bad.clone()), "app").is_err(), "{bad}");
        }
        // the launcher's lines: a chown of the folder while it is empty, after copy_up's fill
        let mut mts = ok.clone();
        mts[0].owner = Some("1000:0".into());
        let body = mount_body_of("app", mts.iter().enumerate(), true, false).join("\n");
        assert!(
            body.contains("      $BB mkdir -p /data/vol/bind-db\n      [ -n \"$($BB ls -A /data/vol/bind-db)\" ] || $BB chown 1000:0 /data/vol/bind-db\n      $BB mount --bind /data/vol/bind-db $R/db || exit 125"),
            "{body}"
        );
        let fill = body.find("$BB cp -a $R/files/. /data/vol/files/").unwrap();
        let own = body
            .find("[ -n \"$($BB ls -A /data/vol/files)\" ] || $BB chown 1000:0 /data/vol/files")
            .unwrap();
        assert!(fill < own, "{body}");
        assert!(
            body.contains("    [ -n \"$($BB ls -A /data/vol/n1)\" ] || $BB chown 1000 /data/vol/n1\n    $BB mkdir -p /data/vol/n1 && $BB mount --bind /data/vol/n1 $R/data"),
            "{body}"
        );
        // without owner: no chown of a folder of the data disk
        let o = postgres_like();
        let (run, _) = scripts(&o, "/root", None, 8);
        assert!(!run.contains("|| $BB chown"), "{run}");
        // the lines run: an empty folder gets the owner, a filled one keeps its own
        let tmp = std::env::temp_dir().join(format!("oci-owner-run-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("vol/full")).unwrap();
        fs::write(tmp.join("vol/full/x"), "1").unwrap();
        let ts = tmp.to_string_lossy().into_owned();
        let two = mounts_of(
            Some(json!([
                {"src": "/data/vol/empty", "dst": "/e", "owner": "1000:0"},
                {"src": "/data/vol/full", "dst": "/f", "owner": "1000:0"}
            ])),
            "app",
        )
        .unwrap();
        let lines = mount_body_of("app", two.iter().enumerate(), true, false)
            .join("\n")
            .replace("/data/vol", &format!("{ts}/vol"));
        let script = format!(
            "BB=\nR={ts}/img\nhmnt() {{ false; }}\nmount() {{ :; }}\nchown() {{ echo \"$2 $1\" >> {ts}/chowned; }}\n{lines}\n"
        );
        let st = std::process::Command::new("sh")
            .arg("-c")
            .arg(&script)
            .status()
            .unwrap();
        assert!(st.success(), "{script}");
        assert_eq!(
            fs::read_to_string(tmp.join("chowned")).unwrap(),
            format!("{ts}/vol/empty 1000:0\n"),
            "{script}"
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    /// Milestone 443 (tentative number): `pid_namespace: true` starts the program as process 1 of
    /// a PID namespace of its own: the launcher checks the kernel, runs `unshare -m -p` before
    /// the chroot, and the parent runs as root with the user's `chpst` after its `/proc` mount;
    /// without the key the launcher is the one it was, at every epoch.
    #[test]
    fn pid_namespace_makes_the_program_process_1() {
        let mut o = postgres_like();
        o.user = "abc".into();
        o.final_cmd = "'/init'".into();
        for epoch in [5, 7, 8] {
            o.pid_namespace = false;
            let (plain, plain_ex) = scripts(&o, "/root", None, epoch);
            assert!(!plain.contains("unshare"), "{plain}");
            o.pid_namespace = true;
            let (run, ex) = scripts(&o, "/root", None, epoch);
            assert_eq!(ex, plain_ex, "the helper runs in the guest's namespaces");
            assert!(
                run.contains("$BB unshare -p true 2>/dev/null || {"),
                "{run}"
            );
            assert!(
                run.contains("exec $BB unshare -m -p --propagation slave $BB chroot $R "),
                "{run}"
            );
            let tail = shq(&format!(
                "cd '/' || exit 127; exec /.hydo/busybox hush -c {} hydo-parent /.hydo/busybox chpst -u 'abc' '/init'",
                shq(PIDNS_PARENT)
            ));
            assert!(run.ends_with(&format!(" {tail}\n")), "{run}");
            // the lines before the tail are the plain launcher's
            let head = |r: &str| r[..r.rfind("exec $BB").unwrap()].to_string();
            let ph = head(&plain);
            assert!(head(&run).starts_with(&ph), "{run}");
        }
        for part in [
            "( /.hydo/busybox mount -t proc proc /proc || exit 125; exec \"$@\" ) & p=$!",
            "trap 'kill -TERM $p 2>/dev/null' TERM",
            "kill -$((c - 128)) $$",
            "exit $c",
        ] {
            assert!(PIDNS_PARENT.contains(part), "{part}");
        }
    }

    /// A stand-in for busybox that records mounts in `$FAKE_T/mounts` (the test's
    /// `/proc/mounts`) and holds a helper's bind of `$FAKE_GATE` until the launcher has mounted
    /// the tmpfs under it or waits for the lock: the order of open item 162, forced.
    const FAKE_BB: &str = r#"#!/bin/sh
T=$FAKE_T
a=$1; shift
case $a in
mountpoint) [ "$1" = -q ] && shift; grep -q " $1 " "$T/mounts" ;;
grep) exec grep "$@" ;;
mount)
  if [ "$1" = --bind ] || [ "$1" = --rbind ]; then src=$2; dst=$3; typ=${1#--}
  else shift 2; if [ "$1" = -o ]; then shift 2; fi; src=$1; dst=$2; typ=tmpfs; fi
  if [ -n "$FAKE_GATE" ] && [ "$dst" = "$FAKE_GATE" ]; then
    : > "$T/at-gate"; n=0
    until grep -q " $FAKE_GATE/shm " "$T/mounts" || [ -e "$T/waiting" ]; do
      sleep 0.01; n=$((n + 1)); [ $n -lt 1000 ] || break
    done
  fi
  echo "$src $dst $typ rw 0 0" >> "$T/mounts" ;;
mkdir) for x in "$@"; do case $x in "$T"/*) mkdir -p "$x" ;; esac; done ;;
lock) n=0; until mkdir "$1.d" 2>/dev/null; do : > "$T/waiting"; sleep 0.01; n=$((n + 1)); [ $n -lt 1000 ] || exit 1; done ;;
unlock) rmdir "$1.d" ;;
*) : ;;
esac
"#;

    /// Runs a helper (`exec`) and then the launcher (`run`) of `scripts(.., epoch)` with
    /// [`FAKE_BB`]: the helper starts first and is held at its bind of `/dev` until the
    /// launcher has mounted `/dev/shm` or waits for the lock. Returns the mounts in their order
    /// as (source, mount point).
    fn helper_then_launcher(epoch: u64) -> Vec<(String, String)> {
        // not `hydo-...`: the scripts' `/tmp/hydo` is replaced below, and on Linux the temporary
        // folder is `/tmp`, so a name that starts with `hydo` would be replaced too
        let t = std::env::temp_dir().join(format!("oci-once-{}-{epoch}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(&t).unwrap();
        let ts = t.to_string_lossy().into_owned();
        fs::write(t.join("bb"), FAKE_BB).unwrap();
        fsx::chmod(&t.join("bb"), 0o755).unwrap();
        fs::write(t.join("mounts"), "").unwrap();
        let (run, ex) = scripts(&postgres_like(), "/root", None, epoch);
        let lock = format!("{ts}/hydo/oci-mnt.db.lock");
        let fake = |s: &str| {
            s.replace("BB=/bin/busybox", &format!("BB={ts}/bb"))
                .replace("/tmp/hydo", &format!("{ts}/hydo"))
                .replace("/proc/mounts", &format!("{ts}/mounts"))
                .replace(
                    &format!("exec 9> {lock}; $BB flock 9"),
                    &format!("$BB lock {lock}"),
                )
                .replace("exec 9>&-", &format!("$BB unlock {lock}"))
        };
        fs::write(t.join("run"), fake(&run)).unwrap();
        fs::write(t.join("exec"), fake(&ex)).unwrap();
        let mut helper = std::process::Command::new("sh")
            .arg(t.join("exec"))
            .arg("true")
            .env("FAKE_T", &t)
            .env("FAKE_GATE", "/oci/db/dev")
            .spawn()
            .unwrap();
        let mut n = 0;
        while !t.join("at-gate").exists() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            n += 1;
            assert!(n < 1000, "the helper never reached its bind of /dev");
        }
        let st = std::process::Command::new("sh")
            .arg(t.join("run"))
            .env("FAKE_T", &t)
            .env("FAKE_GATE", "")
            .status()
            .unwrap();
        assert!(st.success(), "the launcher: {st}\n{run}");
        assert!(helper.wait().unwrap().success(), "the helper failed");
        let mounts = fs::read_to_string(t.join("mounts")).unwrap();
        let _ = fs::remove_dir_all(&t);
        mounts
            .lines()
            .map(|l| {
                let w: Vec<&str> = l.split(' ').collect();
                (w[0].to_string(), w[1].to_string())
            })
            .collect()
    }

    /// Whether the mount at `at` (its last one) is visible: no mount comes after it on its own
    /// place or on a folder above it.
    fn visible(m: &[(String, String)], at: &str) -> bool {
        let Some(i) = m.iter().rposition(|(_, d)| d == at) else {
            return false;
        };
        !m[i + 1..]
            .iter()
            .any(|(_, d)| at == d || at.starts_with(&format!("{d}/")))
    }

    /// Open item 162 (Milestone 317): a readiness check's `hydo-oci` helper that looked at the
    /// service's `/dev` before the launcher bound it, and binds it after the launcher mounted
    /// the service's `/dev/shm` tmpfs. The launcher before the fingerprint epoch 5 puts a second
    /// `/dev` over the tmpfs; from epoch 5 the system folders are bound once, under the lock,
    /// before the `mounts:`, and the tmpfs stays visible.
    #[test]
    fn a_helper_beside_the_launcher_never_hides_the_shm_tmpfs() {
        let before = helper_then_launcher(4);
        let devs = before.iter().filter(|(_, d)| d == "/oci/db/dev").count();
        assert_eq!(devs, 2, "{before:?}");
        assert!(!visible(&before, "/oci/db/dev/shm"), "{before:?}");

        let after = helper_then_launcher(5);
        for d in BINDS {
            let at = format!("/oci/db/{d}");
            let n = after.iter().filter(|(_, x)| *x == at).count();
            assert_eq!(n, 1, "{at}: {after:?}");
        }
        for at in [
            "/oci/db/run",
            "/oci/db/dev/shm",
            "/oci/db/docker-entrypoint-initdb.d",
            "/oci/db/var/lib/postgresql/data",
        ] {
            assert!(visible(&after, at), "{at}: {after:?}");
        }
        // the system folders first, then the mounts: in their order
        let pos = |at: &str| after.iter().position(|(_, d)| d == at).unwrap();
        assert!(pos("/oci/db/data") < pos("/oci/db/run"), "{after:?}");
        assert!(pos("/oci/db/dev/shm") < pos("/oci/db/docker-entrypoint-initdb.d"));
    }

    /// The launcher and the helper of the fingerprint epoch 5 share one block under the lock
    /// (the helper adds only its usage line), and the shared tree of `root.share_images` is
    /// bound inside it; an image built before keeps the launcher it was built with.
    #[test]
    fn the_launchers_of_each_epoch() {
        let o = postgres_like();
        let (run, ex) = scripts(&o, "/root", Some("app"), 5);
        let lock = "  $BB mkdir -p /tmp/hydo; exec 9> /tmp/hydo/oci-mnt.db.lock; $BB flock 9\n";
        let share = "    hmnt $R || $BB mount --bind /oci/app $R || exit 125\n";
        // Milestone 338: /sys recursively, so its cgroup2 mount comes with it
        let binds = "    hmnt $R/proc || $BB mount --bind /proc $R/proc || exit 125\n    hmnt $R/sys || $BB mount --rbind /sys $R/sys || exit 125\n    hmnt $R/dev || $BB mount --bind /dev $R/dev || exit 125\n";
        for s in [&run, &ex] {
            let (l, sh, b) = (
                s.find(lock).unwrap(),
                s.find(share).unwrap(),
                s.find(binds).unwrap(),
            );
            assert!(l < sh && sh < b && b < s.find("/dev/shm").unwrap(), "{s}");
            assert!(!s.contains("mountpoint"), "{s}");
            assert_eq!(s.matches(binds).count(), 1, "{s}");
        }
        let usage =
            "[ $# -gt 0 ] || { echo \"usage: hydo-oci db <command> [args]\" >&2; exit 2; }\n";
        assert_eq!(
            ex.find(usage),
            ex.find("BB=/bin/busybox R=/oci/db\n").map(|i| i + 26)
        );
        assert_eq!(
            run[..run.rfind("exec $BB chroot").unwrap()],
            ex[..ex.rfind("exec $BB chroot").unwrap()].replacen(usage, "", 1)
        );
        // before epoch 5: the binds on every start, outside the lock, as built until Milestone 317
        let (run4, ex4) = scripts(&o, "/root", Some("app"), 4);
        let head4 = "BB=/bin/busybox R=/oci/db\n$BB grep -q \" $R \" /proc/mounts || $BB mount --bind /oci/app $R || exit 125\nfor d in proc sys dev tmp data; do $BB mountpoint -q $R/$d || $BB mount --bind /$d $R/$d || exit 125; done\nif [ ! -f /tmp/hydo/oci-mnt.db.done ]; then\n";
        assert!(run4.contains(head4), "{run4}");
        assert!(
            ex4.contains(&head4.replacen("for d in", &format!("{usage}for d in"), 1)),
            "{ex4}"
        );
    }

    /// The mounts of one launcher (`run`) of `scripts(.., epoch)` for the service `db`, which
    /// shares the tree of `app` when `shares`, run with [`FAKE_BB`], as (source, mount point).
    /// The scripts' `/tmp/hydo` is the test's folder; the guest's other folders stay as written.
    fn launcher_mounts(epoch: u64, shares: bool) -> Vec<(String, String)> {
        launcher_mounts_of(&postgres_like(), "", epoch, shares)
    }

    /// [`launcher_mounts`] of the service `o` (named `db`); `tag` names the test's folder.
    fn launcher_mounts_of(
        o: &OciService,
        tag: &str,
        epoch: u64,
        shares: bool,
    ) -> Vec<(String, String)> {
        // not `hydo-...`: see helper_then_launcher
        let t = std::env::temp_dir().join(format!(
            "oci-tmp{tag}-{}-{epoch}-{shares}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(&t).unwrap();
        let ts = t.to_string_lossy().into_owned();
        fs::write(t.join("bb"), FAKE_BB).unwrap();
        fsx::chmod(&t.join("bb"), 0o755).unwrap();
        fs::write(t.join("mounts"), "").unwrap();
        let (run, _) = scripts(o, "/root", shares.then_some("app"), epoch);
        let lock = format!("{ts}/hydo/oci-mnt.db.lock");
        let run = run
            .replace("BB=/bin/busybox", &format!("BB={ts}/bb"))
            .replace("/tmp/hydo", &format!("{ts}/hydo"))
            .replace("/proc/mounts", &format!("{ts}/mounts"))
            .replace(
                &format!("exec 9> {lock}; $BB flock 9"),
                &format!("$BB lock {lock}"),
            )
            .replace("exec 9>&-", &format!("$BB unlock {lock}"));
        fs::write(t.join("run"), &run).unwrap();
        let st = std::process::Command::new("sh")
            .arg(t.join("run"))
            .env("FAKE_T", &t)
            .env("FAKE_GATE", "")
            .status()
            .unwrap();
        assert!(st.success(), "the launcher: {st}\n{run}");
        let mounts = fs::read_to_string(t.join("mounts")).unwrap();
        let _ = fs::remove_dir_all(&t);
        mounts
            .lines()
            .map(|l| {
                let w: Vec<&str> = l.split(' ').collect();
                // the test's folder back to the guest's /tmp/hydo
                let back = |x: &str| x.replace(&ts, "/tmp");
                (back(w[0]), back(w[1]))
            })
            .collect()
    }

    /// Open item 147 (Milestone 331): two services of one image met each other's lock files in
    /// `/tmp`, with `root.share_images` and without it, because every image service had the
    /// guest's own `/tmp`. From the fingerprint epoch 5 a service's `/tmp` is the guest's
    /// `/tmp/oci/<service>`, with the guest's `/tmp/hydo` at its `/tmp/hydo` and the guest's
    /// `/tmp` at `/.hydo/tmp`; an image built before keeps the guest's `/tmp`.
    #[test]
    fn each_image_service_has_its_own_tmp_from_epoch_5() {
        for shares in [false, true] {
            let five = launcher_mounts(5, shares);
            let pair = |s: &str, d: &str| (s.to_string(), d.to_string());
            for want in [
                pair("/tmp/oci/db", "/oci/db/tmp"),
                pair("/tmp/hydo", "/oci/db/tmp/hydo"),
                pair("/tmp", "/oci/db/.hydo/tmp"),
                pair("/data", "/oci/db/data"),
                // Milestone 338: by `--rbind`, once
                pair("/sys", "/oci/db/sys"),
            ] {
                assert_eq!(
                    five.iter().filter(|m| **m == want).count(),
                    1,
                    "{want:?}: {five:?}"
                );
            }
            assert!(visible(&five, "/oci/db/tmp/hydo"), "{five:?}");
            assert!(!five.contains(&pair("/tmp", "/oci/db/tmp")), "{five:?}");
            if shares {
                assert_eq!(five[0], pair("/oci/app", "/oci/db"), "{five:?}");
            }
            let four = launcher_mounts(4, shares);
            assert!(four.contains(&pair("/tmp", "/oci/db/tmp")), "{four:?}");
            assert!(!four.iter().any(|(_, d)| d.starts_with("/oci/db/tmp/")));
        }
        let o = postgres_like();
        let (run5, ex5) = scripts(&o, "/root", None, 5);
        let env = "'HYDO_BUGGIFY_FILE=/.hydo/tmp/hydo-buggify'";
        assert!(run5.contains(env) && ex5.contains(env), "{run5}");
        let (run4, _) = scripts(&o, "/root", None, 4);
        assert!(!run4.contains("HYDO_BUGGIFY_FILE"), "{run4}");
        // a service's own HYDO_BUGGIFY_FILE wins
        let mut own = postgres_like();
        own.env.push(("HYDO_BUGGIFY_FILE".into(), "/x".into()));
        let (run, _) = scripts(&own, "/root", None, 5);
        assert!(
            !run.contains(env) && run.contains("'HYDO_BUGGIFY_FILE=/x'"),
            "{run}"
        );
    }

    /// Open item 144 (Milestone 338): from the fingerprint epoch 5 the launcher and the helper
    /// bind the guest's `/sys` recursively, so the service finds the cgroup2 files that the host
    /// controller mounted on `/sys/fs/cgroup`; `/proc` and `/dev` stay plain binds, and an image
    /// built before keeps the plain bind of `/sys`.
    #[test]
    fn sys_is_bound_recursively_from_epoch_5() {
        let o = postgres_like();
        let (run5, ex5) = scripts(&o, "/root", None, 5);
        let rbind = "hmnt $R/sys || $BB mount --rbind /sys $R/sys || exit 125";
        assert!(run5.contains(rbind) && ex5.contains(rbind), "{run5}");
        assert_eq!(run5.matches("--rbind").count(), 1, "{run5}");
        for d in ["proc", "dev"] {
            let l = format!("hmnt $R/{d} || $BB mount --bind /{d} $R/{d} || exit 125");
            assert!(run5.contains(&l), "{run5}");
        }
        let (run4, ex4) = scripts(&o, "/root", None, 4);
        assert!(
            !run4.contains("--rbind") && !ex4.contains("--rbind"),
            "{run4}"
        );
    }

    /// Milestone 424: from the fingerprint epoch 8 the launcher of an image service without a
    /// mount on `/dev/shm` mounts Docker's tmpfs of 64 MiB there (mode 1777); a service with its
    /// own keeps only its own, and an image of epoch 7 has none (its bytes stay).
    #[test]
    fn dev_shm_of_its_own_from_epoch_8() {
        let bare = test_service("worker", Value::Null, json!([]), false);
        let (run7, ex7) = scripts(&bare, "/root", None, 7);
        assert!(
            !run7.contains("/dev/shm") && !ex7.contains("/dev/shm"),
            "{run7}"
        );
        let (run8, ex8) = scripts(&bare, "/root", None, 8);
        for t in [&run8, &ex8] {
            assert!(
                t.contains("[ -e $R/dev/shm ] || $BB mkdir -p $R/dev/shm"),
                "{t}"
            );
            assert!(
                t.contains("$BB mount -t tmpfs -o size=64m none /tmp/hydo/oci-tmpfs/worker/0"),
                "{t}"
            );
            assert!(
                t.contains("$BB chmod 1777 /tmp/hydo/oci-tmpfs/worker/0"),
                "{t}"
            );
            assert!(
                t.contains("$BB mount --bind /tmp/hydo/oci-tmpfs/worker/0 $R/dev/shm"),
                "{t}"
            );
        }
        let own = test_service(
            "worker",
            Value::Null,
            json!([{"tmpfs": true, "dst": "/dev/shm", "size": "128m"}]),
            false,
        );
        let (run8, _) = scripts(&own, "/root", None, 8);
        assert_eq!(
            run8.matches("$R/dev/shm").count(),
            scripts(&own, "/root", None, 7)
                .0
                .matches("$R/dev/shm")
                .count()
        );
        assert!(
            run8.contains("size=128m") && !run8.contains("size=64m"),
            "{run8}"
        );
    }

    /// Milestone 431 (the NocoDB onboarding): a mount on `/tmp`, a tmpfs or a volume, takes the
    /// place of the guest's folder `/tmp/oci/<service>`; the run files and the guest's `/tmp`
    /// are bound on it, and the other mounts keep their indexes.
    #[test]
    fn a_mount_on_tmp_takes_the_place_of_the_own_folder() {
        for (tag, m) in [
            ("t", json!({"tmpfs": true, "dst": "/tmp", "size": "32m"})),
            ("v", json!({"src": "/data/vol/tmp", "dst": "/tmp/"})),
        ] {
            let o = test_service(
                "db",
                Value::Null,
                json!([{"tmpfs": true, "dst": "/run"}, m, {"tmpfs": true, "dst": "/var/cache"}]),
                false,
            );
            let got = launcher_mounts_of(&o, tag, 7, false);
            let at = |p: &(&str, &str)| {
                got.iter()
                    .position(|(a, b)| a == p.0 && b == p.1)
                    .unwrap_or_else(|| panic!("{p:?} not in {got:?}"))
            };
            let tmp_src = if tag == "t" {
                "/tmp/hydo/oci-tmpfs/db/1"
            } else {
                "/data/vol/tmp"
            };
            let order = [
                at(&(tmp_src, "/oci/db/tmp")),
                at(&("/tmp/hydo", "/oci/db/tmp/hydo")),
                at(&("/tmp", "/oci/db/.hydo/tmp")),
                at(&("/tmp/hydo/oci-tmpfs/db/0", "/oci/db/run")),
                at(&("/tmp/hydo/oci-tmpfs/db/2", "/oci/db/var/cache")),
            ];
            assert!(order.windows(2).all(|w| w[0] < w[1]), "{got:?}");
            assert!(
                !got.iter().any(|(a, _)| a.starts_with("/tmp/oci/")),
                "{got:?}"
            );
        }
        // the check-time message no longer names /tmp
        let e = mounts_of(Some(json!([{"tmpfs": true, "dst": "/proc"}])), "db")
            .err()
            .unwrap()
            .message();
        assert!(e.contains("other than / /proc /sys /dev /data ("), "{e}");
    }

    /// Milestone 431 (the Plane onboarding): the service's own readiness check runs its
    /// `hydo-oci` commands as the service's user from the fingerprint epoch 8 or with
    /// `guest.ready_as_user: true`; every other caller, and a service of root, as before.
    #[test]
    fn the_readiness_check_runs_as_the_services_user() {
        let mut o = test_service("mq", Value::Null, json!([]), false);
        o.user = "rabbitmq".into();
        let line = "[ \"$HYDO_PROBE\" = 'mq' ] && exec $BB chroot $R";
        let as_user = "exec /.hydo/busybox chpst -u '\\''rabbitmq'\\'' \"$@\"";
        for (epoch, key, want) in [
            (7, None, false),
            (7, Some(true), true),
            (8, None, true),
            (8, Some(false), false),
        ] {
            o.ready_as_user = key;
            let (run, ex) = scripts(&o, "/root", None, epoch);
            let what = format!("epoch {epoch}, key {key:?}:\n{ex}");
            assert_eq!(ex.contains(line), want, "{what}");
            assert_eq!(ex.contains(as_user), want, "{what}");
            assert!(!run.contains("HYDO_PROBE"), "{run}");
            // the root command stays the helper's last line
            assert!(
                ex.ends_with("'cd \"$0\" || exit 127; exec \"$@\"' '/' \"$@\"\n"),
                "{what}"
            );
            let st = std::process::Command::new("sh")
                .args(["-n", "-c", &ex])
                .status()
                .unwrap();
            assert!(st.success(), "{what}");
        }
        o.user = String::new();
        o.ready_as_user = Some(true);
        assert!(!scripts(&o, "/root", None, 8).1.contains("HYDO_PROBE"));
    }

    /// Milestone 512 (tentative number): the launcher and the helper give the service's programs
    /// Docker's `HOSTNAME`, the host name they run under, from the fingerprint epoch 10 or with
    /// `guest.hostname_env: true`, unless the image or `env:` sets it; before, nothing changes.
    #[test]
    fn the_programs_get_hostname_from_epoch_10_or_the_key() {
        let mut o = test_service("app", Value::Null, json!([]), false);
        let var = "HOSTNAME=\"$($BB hostname)\"";
        for (epoch, key, want) in [
            (9, None, false),
            (9, Some(true), true),
            (10, None, true),
            (10, Some(false), false),
        ] {
            o.hostname_env = key;
            let (run, ex) = scripts(&o, "/root", None, epoch);
            let what = format!("epoch {epoch}, key {key:?}:\n{run}");
            assert_eq!(run.contains(var), want, "{what}");
            assert_eq!(ex.contains(var), want, "{what}");
            for t in [&run, &ex] {
                let st = std::process::Command::new("sh")
                    .args(["-n", "-c", t])
                    .status()
                    .unwrap();
                assert!(st.success(), "{what}");
            }
        }
        // the image's or the service's own value wins, as under Docker
        o.hostname_env = Some(true);
        o.env = vec![("HOSTNAME".into(), "mine".into())];
        let (run, _) = scripts(&o, "/root", None, 10);
        assert!(
            !run.contains(var) && run.contains("'HOSTNAME=mine'"),
            "{run}"
        );
    }

    /// Milestone 431 (the Plane onboarding): an image service's tree gets the guest's
    /// resolv.conf with `guest.resolv_conf: true` (from the fingerprint epoch 8 by default), over
    /// the image's own; without it the tree keeps the image's file.
    #[test]
    fn the_tree_gets_the_guests_resolv_conf() {
        let d = std::env::temp_dir().join(format!("oci-resolv-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("bb"), "busybox").unwrap();
        for key in [None, Some(false), Some(true)] {
            let root = d.join(format!("{key:?}"));
            fs::create_dir_all(root.join("etc")).unwrap();
            fs::write(root.join("etc/resolv.conf"), "nameserver 192.0.2.53\n").unwrap();
            let mut o = test_service("mq", Value::Null, json!([]), false);
            o.resolv_conf = key;
            let mut t = Tree::new(root.clone()).unwrap();
            unpack(&o, &mut t, &d.join("tmp"), &d.join("bb"), HOSTS, None).unwrap();
            let got = fs::read_to_string(root.join("etc/resolv.conf")).unwrap();
            let on = key.unwrap_or(hydo_image::defaults(hydo_image::EPOCH, "x86_64").resolv_conf);
            if on {
                assert_eq!(got, crate::shell::resolv_conf_text(hydo_image::EPOCH));
            } else {
                assert_eq!(got, "nameserver 192.0.2.53\n");
            }
        }
        let _ = fs::remove_dir_all(&d);
        assert!(crate::shell::RESOLV_CONF.contains("\noptions timeout:0 attempts:1\n"));
        assert!(!crate::shell::RESOLV_CONF.contains("nameserver"));
        // Milestone 552 (tentative number): from the epoch 11 the file names Docker's address of
        // its DNS server, with the same options; the epochs before keep the file without it
        let named = crate::shell::RESOLV_CONF_NAMESERVER;
        assert!(named.contains("\nnameserver 127.0.0.11\noptions timeout:0 attempts:1\n"));
        for e in 8..=10 {
            assert_eq!(crate::shell::resolv_conf_text(e), crate::shell::RESOLV_CONF);
        }
        assert_eq!(crate::shell::resolv_conf_text(11), named);
    }

    /// Milestone 453 (tentative number): a layer applied from a build folder's kept layer gives
    /// the tree that its tar gives: the names, bytes, modes, links and owners; its regular files
    /// are the kept ones under a second name, and `root.fix_pyc` changes the tree's cache file
    /// without changing the kept one. A kept file of another size is no kept layer.
    #[test]
    fn a_kept_layer_gives_the_tree_its_tar_gives() {
        use std::os::unix::fs::MetadataExt;
        let d = std::env::temp_dir().join(format!("oci-kept-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let src = d.join("src");
        fs::create_dir_all(src.join("a/__pycache__")).unwrap();
        fs::create_dir_all(src.join("b")).unwrap();
        fs::write(src.join("a/x"), "x bytes\n").unwrap();
        fs::write(src.join("a/y"), "#!/bin/sh\n").unwrap();
        fsx::chmod(&src.join("a/y"), 0o755).unwrap();
        std::os::unix::fs::symlink("x", src.join("a/l")).unwrap();
        fs::hard_link(src.join("a/x"), src.join("b/h")).unwrap();
        fs::write(src.join("a/m.py"), "v = 1\n").unwrap();
        let mut pyc = 3495u16.to_le_bytes().to_vec();
        pyc.extend_from_slice(b"\r\n\0\0\0\0\x07\0\0\0\x63\0\0\0code");
        fs::write(src.join("a/__pycache__/m.cpython-311.pyc"), &pyc).unwrap();
        let tar = d.join("layer.tar");
        // COPYFILE_DISABLE: no AppleDouble members from the Mac's tar
        let ok = std::process::Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            .arg("-cf")
            .arg(&tar)
            .arg("-C")
            .arg(&src)
            .args(["a", "b"])
            .status()
            .unwrap();
        assert!(ok.success());
        let cache = d.join("layers");
        let mut c = LayerCache::new(&cache, &d.join("r1")).unwrap();
        let diff = "sha256:00ff";
        let (kd, none) = c.take(diff).unwrap();
        assert!(none.is_none());
        let mut t1 = Tree::new(d.join("r1")).unwrap();
        t1.apply_layer(&tar, Some(&kd)).unwrap();
        // a second use in one build unpacks the tar
        assert!(c.take(diff).is_none());
        let mut c2 = LayerCache::new(&cache, &d.join("r2")).unwrap();
        let (kd2, mems) = c2.take(diff).unwrap();
        let mems = mems.expect("the kept layer");
        let mut t2 = Tree::new(d.join("r2")).unwrap();
        t2.apply_kept(&kd2, &mems).unwrap();
        let mut t3 = Tree::new(d.join("r3")).unwrap();
        t3.apply_layer(&tar, None).unwrap();
        assert_eq!(t2.meta, t3.meta);
        assert_eq!(t1.meta, t3.meta);
        let look = |r: &Path| -> Vec<(String, u32, String)> {
            let mut v = Vec::new();
            for w in fsx::walk(r).unwrap() {
                for f in w.files.iter().chain(w.dirs.iter()) {
                    let p = w.dir.join(f);
                    let m = fs::symlink_metadata(&p).unwrap();
                    let what = if m.file_type().is_symlink() {
                        format!("-> {}", fs::read_link(&p).unwrap().display())
                    } else if m.is_file() {
                        String::from_utf8_lossy(&fs::read(&p).unwrap()).into_owned()
                    } else {
                        "dir".into()
                    };
                    let rel = p.strip_prefix(r).unwrap().display().to_string();
                    v.push((rel, m.mode(), what));
                }
            }
            v.sort();
            v
        };
        assert_eq!(look(&d.join("r2")), look(&d.join("r3")));
        let ino = |p: &Path| fs::metadata(p).unwrap().ino();
        let r2 = d.join("r2");
        assert_eq!(
            ino(&r2.join("a/x")),
            ino(&r2.join("b/h")),
            "the layer's hard link"
        );
        let kept_x = mems
            .iter()
            .position(|m| m.name.trim_start_matches("./") == "a/x")
            .unwrap();
        let blob = kd2.join("f").join(kept_x.to_string());
        assert_eq!(
            ino(&r2.join("a/x")),
            ino(&blob),
            "a second name of the kept file"
        );
        // root.fix_pyc writes a new file in the tree; the kept one keeps its bytes
        let pi = mems
            .iter()
            .position(|m| m.name.ends_with("m.cpython-311.pyc"))
            .unwrap();
        let pblob = kd2.join("f").join(pi.to_string());
        assert_eq!(crate::pyc::fix_tree(&r2, 1600000000).unwrap(), 1);
        assert_eq!(fs::read(&pblob).unwrap(), pyc);
        assert_ne!(
            fs::read(r2.join("a/__pycache__/m.cpython-311.pyc")).unwrap(),
            pyc
        );
        assert_eq!(
            fs::metadata(r2.join("a/__pycache__/m.cpython-311.pyc"))
                .unwrap()
                .mode()
                & 0o777,
            fs::metadata(&pblob).unwrap().mode() & 0o777
        );
        // a kept file that changed size: the layer is not kept
        fs::write(&blob, "longer bytes than before\n").unwrap();
        assert!(LayerCache::read_members(&kd2).is_none());
        // prune: only the layers of the build
        fs::create_dir_all(cache.join("aa")).unwrap();
        c2.prune();
        assert!(!cache.join("aa").exists() && kd2.exists());
        let _ = fs::remove_dir_all(&d);
    }
}
