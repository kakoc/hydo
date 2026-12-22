//! Services built locally (a Compose `build:`), M214. `hydo compose` builds such an image itself
//! when a Docker CLI answers and no image file or pin is there yet, so that one import gives the
//! whole manifest (the image's HEALTHCHECK, EXPOSE and VOLUME are read from the file) and records
//! the pin in the lock file. The generated fetch-images.sh builds the image again where its file
//! is missing (a fresh checkout, the other architecture) with `hydo-fetch-image build`, which
//! checks the new file against the pin: a build that gives other bytes stops, and is kept beside
//! the file, until it is accepted with `HYDO_ACCEPT_REBUILD=1`.
//!
//! An image that `hydo compose --from-docker` saved from the local Docker (Milestone 320) is
//! pinned the same way, with `from_docker: true`: fetch-images.sh saves it again with
//! `hydo-fetch-image docker` ([`save`], [`docker_main`]) and checks it against the pin.
//!
//! A pin is the digest that hydo reads from the file: the image config's digest of a
//! `docker save` archive, or the manifest's digest of an OCI layout ([`ocilocal`]). The lock
//! entry of a local build has `local_build: true` and the same fields as a registry image's.

use crate::ocilocal;
use crate::pyval::{dumps_indent1_sorted, from_json, pstr, Y};
use crate::shlex;
use std::os::fd::AsFd;
use std::path::Path;
use std::process::{Command, Stdio};

/// The guest architecture this machine builds, as fetch-images.sh decides it: arm64 on a Mac,
/// x86_64 elsewhere.
pub fn host_arch() -> &'static str {
    if cfg!(target_os = "macos") {
        "arm64"
    } else {
        "x86_64"
    }
}

/// The image platform's architecture name of a guest architecture (x86_64 -> amd64).
pub fn plat_key(arch: &str) -> &'static str {
    if arch == "x86_64" {
        "amd64"
    } else {
        "arm64"
    }
}

/// What looking for a Docker CLI found.
#[derive(Clone, Debug)]
pub enum Docker {
    /// A CLI whose `version` answered (so its engine runs).
    Found(String),
    /// A CLI that is installed but whose `version` failed: the engine does not run.
    NotRunning(String),
    /// No CLI at all.
    Missing(Vec<String>),
}

/// The Docker CLI to build with: `given` (a name or a path), else `docker`, else `podman`. A
/// candidate counts when `<cli> version` exits 0, which needs a running engine.
pub fn find_docker(given: Option<&str>) -> Docker {
    let cands: Vec<String> = match given {
        Some(g) if !g.is_empty() => vec![g.to_string()],
        _ => vec!["docker".into(), "podman".into()],
    };
    let mut not_running = None;
    for c in &cands {
        match Command::new(c)
            .arg("version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            Ok(s) if s.success() => return Docker::Found(c.clone()),
            Ok(_) => {
                not_running.get_or_insert_with(|| c.clone());
            }
            Err(_) => {}
        }
    }
    match not_running {
        Some(c) => Docker::NotRunning(c),
        None => Docker::Missing(cands),
    }
}

/// What to do when no Docker CLI can build: what to install or start.
pub fn docker_hint(d: &Docker) -> String {
    match d {
        Docker::Found(c) => format!("{c} is there"),
        Docker::NotRunning(c) => format!(
            "`{c} version` found no running engine: start it (Docker Desktop, `colima start`, \
             `podman machine start`, or `sudo systemctl start docker` on Linux)"
        ),
        Docker::Missing(c) => format!(
            "no Docker CLI was found (tried {}): install Docker Engine on Linux \
             (https://docs.docker.com/engine/install/), Docker Desktop or Colima on a Mac \
             (`brew install colima docker && colima start`), or Podman; name another compatible \
             CLI with HYDO_DOCKER=<cli> for fetch-images.sh or --docker <cli> for hydo compose",
            c.join(" and ")
        ),
    }
}

/// The command lines that make the file by hand, for messages.
pub fn by_hand(arch: &str, tag: &str, args: &[String], out: &str) -> String {
    format!(
        "docker build --platform linux/{} -t {} {} && docker save -o {} {}",
        plat_key(arch),
        shlex::quote(tag),
        quoted(args),
        shlex::quote(out),
        shlex::quote(tag)
    )
}

/// The words, quoted for sh and joined by spaces.
pub fn quoted(args: &[String]) -> String {
    args.iter()
        .map(|a| shlex::quote(a))
        .collect::<Vec<_>>()
        .join(" ")
}

fn run(cmd: &mut Command, what: &str) -> Result<(), String> {
    // the CLI's own output goes to stderr, so that hydo compose's stdout stays as it was
    if let Ok(fd) = std::io::stderr().as_fd().try_clone_to_owned() {
        cmd.stdout(Stdio::from(fd));
    }
    match cmd.stdin(Stdio::null()).status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{what} failed ({s})")),
        Err(e) => Err(format!("{what}: {e}")),
    }
}

/// `<docker> build --platform linux/<arch> -t <tag> <args>` and `<docker> save` into
/// `<out>.part`, in `dir` (where the relative paths of `args` and `out` start). Returns the
/// part file's path and its platform entry (digest, variant, config). `who` starts the line
/// that says what runs.
pub fn build(
    who: &str,
    docker: &str,
    dir: &str,
    arch: &str,
    tag: &str,
    args: &[String],
    out: &str,
) -> Result<(String, Y), String> {
    build_only(who, docker, dir, arch, tag, args)?;
    save_built(docker, dir, arch, tag, out)
}

/// `<docker> save` of the image a build just tagged `tag` into `<out>.part`, in `dir`, with its
/// platform entry, as [`build`] gives them.
pub fn save_built(
    docker: &str,
    dir: &str,
    arch: &str,
    tag: &str,
    out: &str,
) -> Result<(String, Y), String> {
    let abs = Path::new(dir).join(out);
    if let Some(p) = abs.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let part = format!("{}.part", abs.display());
    let _ = std::fs::remove_file(&part);
    let _ = std::fs::remove_dir_all(&part);
    run(
        Command::new(docker)
            .current_dir(dir)
            .args(["save", "-o", &part, tag]),
        &format!("{docker} save"),
    )?;
    match ocilocal::config_from_file(&part, plat_key(arch)) {
        Ok(info) => Ok((part, info)),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e.0)
        }
    }
}

/// `<docker> build --platform linux/<arch> -t <tag> <args>` in `dir`, without a save.
pub fn build_only(
    who: &str,
    docker: &str,
    dir: &str,
    arch: &str,
    tag: &str,
    args: &[String],
) -> Result<(), String> {
    let plat = format!("linux/{}", plat_key(arch));
    eprintln!(
        "{who}: building {tag} for {plat}: {docker} build --platform {plat} -t {} {}",
        shlex::quote(tag),
        quoted(args)
    );
    run(
        Command::new(docker)
            .current_dir(dir)
            .args(["build", "--platform", &plat, "-t", tag])
            .args(args),
        &format!("{docker} build"),
    )
}

/// Move the part file into place (replacing what is there).
pub fn place(part: &str, dst: &str) -> Result<(), String> {
    if Path::new(dst).is_dir() {
        std::fs::remove_dir_all(dst).map_err(|e| format!("{dst}: {e}"))?;
    }
    std::fs::rename(part, dst).map_err(|e| format!("{dst}: {e}"))
}

/// `<docker> save --platform linux/<arch> -o <out>.part <reference>` in `dir` (Milestone 320):
/// an image of the local Docker, for a registry hydo cannot log in to. Returns the part file's
/// path and its platform entry (digest, variant, config). A Docker older than 28 has no
/// `--platform` for `save`: then the image's one platform is saved, and its architecture is
/// checked.
pub fn save(
    who: &str,
    docker: &str,
    dir: &str,
    arch: &str,
    reference: &str,
    out: &str,
) -> Result<(String, Y), String> {
    let plat = format!("linux/{}", plat_key(arch));
    eprintln!(
        "{who}: saving {reference} for {plat} from the local Docker: {docker} save --platform {plat} {}",
        shlex::quote(reference)
    );
    let abs = Path::new(dir).join(out);
    if let Some(p) = abs.parent() {
        std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let part = format!("{}.part", abs.display());
    let _ = std::fs::remove_file(&part);
    let _ = std::fs::remove_dir_all(&part);
    let attempt = |with_platform: bool| -> Result<(), String> {
        let mut c = Command::new(docker);
        c.current_dir(dir).arg("save");
        if with_platform {
            c.args(["--platform", &plat]);
        }
        let o = c
            .args(["-o", &part, reference])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{docker} save: {e}"))?;
        if o.status.success() {
            return Ok(());
        }
        Err(String::from_utf8_lossy(&o.stderr).trim().to_string())
    };
    if let Err(e) = attempt(true) {
        let old = e.contains("unknown flag") || e.contains("--platform");
        if !(old && attempt(false).is_ok()) {
            let _ = std::fs::remove_file(&part);
            return Err(format!(
                "`{docker} save --platform {plat} {reference}` failed: {e}. Pull the image first \
                 (`docker pull --platform {plat} {reference}`, after `docker login`), or build it"
            ));
        }
    }
    match ocilocal::config_from_file(&part, plat_key(arch)) {
        Ok(info) => Ok((part, info)),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e.0)
        }
    }
}

/// `<docker> image inspect --platform linux/<arch> --format {{.Id}} <reference>` (Milestone
/// 482, tentative number): the id by which the local Docker names its image of `reference` for
/// `arch` now. A Docker without `--platform` for `inspect` (before 28, or Podman) is asked
/// without it, and its one image's architecture is checked.
pub fn docker_image_id(docker: &str, arch: &str, reference: &str) -> Result<String, String> {
    let plat = format!("linux/{}", plat_key(arch));
    let ask = |with_platform: bool| -> Result<String, String> {
        let mut c = Command::new(docker);
        c.args(["image", "inspect"]);
        if with_platform {
            c.args(["--platform", &plat]);
        }
        let o = c
            .args(["--format", "{{.Id}} {{.Architecture}}", reference])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{docker} image inspect: {e}"))?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).trim().to_string());
        }
        let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let (id, got) = out.split_once(' ').unwrap_or((out.as_str(), ""));
        if !with_platform && !got.is_empty() && got != plat_key(arch) {
            return Err(format!(
                "the local Docker holds {reference} for linux/{got}, not {plat}"
            ));
        }
        Ok(id.to_string())
    };
    match ask(true) {
        Ok(id) => Ok(id),
        Err(e) if e.contains("unknown flag") || e.contains("--platform") => ask(false),
        Err(e) => Err(e),
    }
}

/// What the local Docker holds under a reference, beside an image file saved from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fresh {
    /// The file holds the local Docker's image (the id given).
    Same(String),
    /// The local Docker's image (the id given) is not the file's: it was built or pulled again
    /// after the file was saved.
    Other(String),
    /// It cannot be told (the reason): the image is not in the local Docker, or the file
    /// cannot be read.
    Unknown(String),
}

/// Milestone 482 (tentative number): whether the image file `out` still holds the local
/// Docker's image of `reference` for `arch`. A local `docker build` under the pinned name, or a
/// pull, gives the name another image, and fetch-images.sh kept the old file because it was
/// there.
pub fn freshness(docker: &str, arch: &str, out: &str, reference: &str) -> Fresh {
    let id = match docker_image_id(docker, arch, reference) {
        Ok(id) => id,
        Err(e) => return Fresh::Unknown(e),
    };
    match ocilocal::file_ids(out) {
        Ok(ids) if ids.contains(&id) => Fresh::Same(id),
        Ok(_) => Fresh::Other(id),
        Err(e) => Fresh::Unknown(e.0),
    }
}

/// Milestone 521: the Dockerfiles in a folder and its folders up to three levels down, as
/// paths relative to it, sorted: files named `Dockerfile`, `Dockerfile.<x>`, `<x>.Dockerfile` or
/// `<x>.dockerfile`, but not a `.dockerignore` file. Hidden folders, `images/` (the saved image
/// files) and the folders of other projects' code (`node_modules/`, `vendor/`, `target/`) are
/// left out.
pub fn dockerfiles_in(dir: &Path) -> Vec<String> {
    fn walk(top: &Path, d: &Path, depth: usize, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut es: Vec<_> = rd.flatten().collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            let name = e.file_name().to_string_lossy().to_string();
            let path = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if depth < 3
                    && !name.starts_with('.')
                    && !matches!(
                        name.as_str(),
                        "images" | "node_modules" | "vendor" | "target"
                    )
                {
                    walk(top, &path, depth + 1, out);
                }
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let is = !lower.ends_with(".dockerignore")
                && (lower == "dockerfile"
                    || lower.starts_with("dockerfile.")
                    || lower.ends_with(".dockerfile"));
            if is {
                if let Ok(rel) = path.strip_prefix(top) {
                    out.push(rel.display().to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out);
    out.sort();
    out
}

/// Milestone 521: what to do when the local Docker does not hold an image that `hydo compose
/// --from-docker` saved from the Docker of the machine that imported the folder (in `dir`, the
/// folder of fetch-images.sh). Before, fetch-images.sh stopped with Docker's own error, and a
/// folder whose image was built by hand from a Dockerfile in it could not make its image on
/// another machine (campaign T).
pub fn missing_from_docker(dir: &Path, arch: &str, rf: &str, why: &str) -> String {
    let files = dockerfiles_in(dir);
    let plat = format!("linux/{}", plat_key(arch));
    let build = match files.as_slice() {
        [f] => format!(
            "docker build --platform {plat} -t {} -f {} <its build context>",
            shlex::quote(rf),
            shlex::quote(f)
        ),
        _ => format!(
            "docker build --platform {plat} -t {} -f <its Dockerfile> <its build context>",
            shlex::quote(rf)
        ),
    };
    let found = match files.as_slice() {
        [] => String::new(),
        [f] => format!(" This folder has the Dockerfile {f}."),
        fs => format!(" This folder has the Dockerfiles {}.", fs.join(", ")),
    };
    format!(
        "fetch-images.sh: {rf} is not in this machine's Docker ({why}). hydo compose \
         --from-docker saved it from the Docker of the machine that imported this folder, so here \
         Docker has to hold it first: pull it (docker pull {q}, after docker login when its \
         registry needs one), or build it from the Dockerfile it came from ({build}), then run \
         sh fetch-images.sh again.{found} So that fetch-images.sh builds it on every machine by \
         itself, give its service in the Compose file `build:` (its context: and dockerfile:) \
         next to `image: {rf}` and run hydo compose again.",
        q = shlex::quote(rf)
    )
}

const DOCKER_USAGE: &str =
    "hydo-fetch-image docker -- save one image from the local Docker and check it against its pin
(fetch-images.sh calls it for the images that `hydo compose --from-docker` took from there).

    hydo-fetch-image docker [--docker CLI] [--accept 0|1] <x86_64|arm64> <out> <lock> <ref>

When <out> is there, it first compares the file with the local Docker's image of <ref> (`<cli>
image inspect --platform linux/<arch>`): the same image, an image the local Docker does not hold,
or no Docker CLI keeps the file and exits 0. Otherwise (no file, or the local Docker's image was
built or pulled again since the file was saved) it runs `<cli> save --platform linux/<arch>
<ref>`, reads the digest of the saved image, and compares it with the lock file's pin for <ref>.
The same digest, or no pin yet (then it is recorded), puts the file at <out>. Another digest
keeps the new file at <out>.rebuilt and exits 1, unless --accept 1 (fetch-images.sh:
HYDO_ACCEPT_REBUILD=1) takes it and re-pins. Exit status 3: no file and no Docker CLI answered.
";

/// `hydo-fetch-image docker ...`: the exit status.
pub fn docker_main(a: &[String]) -> i32 {
    let mut docker: Option<String> = None;
    let mut accept = false;
    let mut pos: Vec<String> = Vec::new();
    let mut i = 0;
    while i < a.len() {
        match a[i].as_str() {
            "--docker" | "--accept" if i + 1 < a.len() => {
                if a[i] == "--docker" {
                    docker = Some(a[i + 1].clone());
                } else {
                    accept = a[i + 1] == "1";
                }
                i += 2;
            }
            x => {
                pos.push(x.to_string());
                i += 1;
            }
        }
    }
    if pos.len() != 4 || !matches!(pos[0].as_str(), "x86_64" | "arm64") {
        eprint!("{DOCKER_USAGE}");
        return 2;
    }
    let (arch, out, lock, rf) = (&pos[0], &pos[1], &pos[2], &pos[3]);
    let p = "fetch-images.sh";
    let pk = plat_key(arch);
    let there = Path::new(out).exists();
    let d = match find_docker(docker.as_deref()) {
        Docker::Found(d) => d,
        // Milestone 482 (tentative number): a file that is there is used without a Docker
        _ if there => {
            eprintln!(
                "{p}: {out} is there; no Docker CLI answers, so it is not compared with the local \
                 Docker's {rf}"
            );
            return 0;
        }
        other => {
            eprintln!(
                "{p}: {out} is saved from the local Docker (hydo compose --from-docker), but {}. \
                 Or make the file yourself: docker save --platform linux/{} -o {} {}",
                docker_hint(&other),
                plat_key(arch),
                shlex::quote(out),
                shlex::quote(rf)
            );
            return 3;
        }
    };
    // Milestone 482 (tentative number): a file that is there is compared with the local
    // Docker's image; before, the script skipped it, and a local `docker build` under the pinned
    // name left the old image in the file, which `hydo build` used without a word
    if there {
        match freshness(&d, arch, out, rf) {
            Fresh::Same(id) => {
                eprintln!("{p}: {out}: the local Docker's {rf} for linux/{pk}, {id}, as saved");
                return 0;
            }
            Fresh::Unknown(why) => {
                eprintln!(
                    "{p}: {out} is there and kept; it is not compared with the local Docker's \
                     {rf}: {why}"
                );
                return 0;
            }
            Fresh::Other(id) => eprintln!(
                "{p}: {out} is not the local Docker's {rf} for linux/{pk} any more: the local \
                 Docker's image is {id}, built or pulled again after the file was saved. Saving it \
                 again"
            ),
        }
    }
    let (part, info) = match save(p, &d, ".", arch, rf, out) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{p}: {rf} for {arch}: {e}");
            // Milestone 521: the image is not in this machine's Docker at all: say what to do
            if let Err(why) = docker_image_id(&d, arch, rf) {
                eprintln!("{}", missing_from_docker(Path::new("."), arch, rf, &why));
            }
            return 1;
        }
    };
    check_pin(&SAVED, p, &part, &info, arch, out, rf, lock, rf, accept)
}

/// Milestone 482 (tentative number): the warnings of `hydo build` about the image files that
/// fetch-images.sh saved from the local Docker (`from_docker: true` in `hydo-compose.lock.json`
/// beside the manifest at `manifest`) for `arch`, whose image the local Docker no longer holds
/// under that name: built or pulled again after the save. Milestone 488 (tentative number): and
/// about the files of Compose `build:` services (`local_build: true`) whose build may give
/// another image now: the local Docker's image under the tag is another one (a `docker compose
/// build` after the file was built), or a file of the build context is newer than the image
/// file ([`newer_in_context`]). Each names the command that saves or builds it again. Nothing
/// when the manifest has no such image.
pub fn stale_warnings(manifest: &str, arch: &str) -> Vec<String> {
    let mdir = Path::new(manifest)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let Some(lock) = std::fs::read(mdir.join("hydo-compose.lock.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    else {
        return Vec::new();
    };
    // the short names (`name:tag`, a service's image_ref) of the images saved from the Docker
    // or built locally, with their lock keys and whether they were built
    let saved: Vec<(String, String, bool)> = lock["images"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(rf, e)| {
            let built = e["local_build"] == serde_json::Value::Bool(true);
            if !built && e["from_docker"] != serde_json::Value::Bool(true) {
                return None;
            }
            let name = e["name"].as_str().unwrap_or("").to_string();
            let short = match e["tag"].as_str() {
                Some(t) if !t.is_empty() => format!("{name}:{t}"),
                _ => name,
            };
            Some((short, rf.clone(), built))
        })
        .collect();
    if saved.is_empty() {
        return Vec::new();
    }
    let Ok(text) = std::fs::read_to_string(manifest) else {
        return Vec::new();
    };
    let Ok(m) = hydo_manifest::yaml::parse_yaml(&text, manifest) else {
        return Vec::new();
    };
    // (the file, the lock key, the tag, built locally)
    let mut files: Vec<(String, String, String, bool)> = Vec::new();
    for sv in m["services"].as_array().into_iter().flatten() {
        let Some(short) = sv["image_ref"].as_str() else {
            continue;
        };
        let Some((_, rf, built)) = saved.iter().find(|(s, rf, _)| s == short || rf == short) else {
            continue;
        };
        let path = match &sv["image"] {
            serde_json::Value::String(p) => p.clone(),
            v => match v[arch].as_str() {
                Some(p) => p.to_string(),
                None => continue,
            },
        };
        if !files.iter().any(|(p, ..)| *p == path) {
            files.push((path, rf.clone(), short.to_string(), *built));
        }
    }
    if files.is_empty() {
        return Vec::new();
    }
    // `docker`, else `podman` (HYDO_DOCKER is fetch-images.sh's variable, not hydo's)
    let docker = match find_docker(None) {
        Docker::Found(d) => Some(d),
        _ => None,
    };
    let script = mdir.join("fetch-images.sh");
    let script_text = std::fs::read_to_string(&script).unwrap_or_default();
    let mut out = Vec::new();
    for (path, rf, tag, built) in files {
        let full = mdir.join(&path);
        if !full.exists() {
            continue;
        }
        let fresh = docker
            .as_deref()
            .map(|d| freshness(d, arch, &full.display().to_string(), &tag));
        // the line of fetch-images.sh that saves or builds this file
        let verb = if built { "build" } else { "docker" };
        let line = script_text
            .lines()
            .find(|l| l.contains(&format!("\"$F\" {verb} ")) && l.contains(&shlex::quote(&path)));
        // a fetch-images.sh of hydo 0.13 and before skips a file that is there
        let old = line.is_some_and(|l| l.contains("|| [ -f ") || l.contains("|| [ -e "));
        let again = |cmd_args: String| -> String {
            if script_text.is_empty() || old {
                format!(
                    "cd {} && {cmd_args}{}",
                    shlex::quote(&mdir.display().to_string()),
                    if old {
                        " (this fetch-images.sh, of an older hydo compose, skips a file that is \
                         there; hydo compose writes one that compares it)"
                    } else {
                        ""
                    }
                )
            } else {
                format!(
                    "HYDO_ACCEPT_REBUILD=1 sh {}",
                    shlex::quote(&script.display().to_string())
                )
            }
        };
        let pk = plat_key(arch);
        if !built {
            let Some(Fresh::Other(id)) = fresh else {
                continue;
            };
            let cmd = again(format!(
                "hydo-fetch-image docker --accept 1 {arch} {} hydo-compose.lock.json {}",
                shlex::quote(&path),
                shlex::quote(&rf)
            ));
            out.push(format!(
                "{} is not the local Docker's {rf} for linux/{pk} any more: the local Docker's \
                 image is {id}, built or pulled again after fetch-images.sh saved the file, and \
                 this build uses the old image. To save the new one and re-pin it: {cmd}",
                full.display()
            ));
            continue;
        }
        // a Compose `build:` service: the command of its line, with --accept 1
        let args = line
            .and_then(|l| l.split_once(" -- "))
            .map(|(_, a)| {
                a.trim_end()
                    .trim_end_matches("|| LOCAL=1")
                    .trim_end()
                    .to_string()
            })
            .unwrap_or_default();
        let cmd = again(format!(
            "hydo-fetch-image build --accept 1 {arch} {} {} hydo-compose.lock.json {} -- {args}",
            shlex::quote(&path),
            shlex::quote(&tag),
            shlex::quote(&rf)
        ));
        let why = match fresh {
            Some(Fresh::Other(id)) => Some(format!(
                "the local Docker's image under {tag} for linux/{pk} is {id}, built again after \
                 fetch-images.sh built the file"
            )),
            _ => {
                let context = shlex::split(&args)
                    .ok()
                    .and_then(|a| a.last().cloned())
                    .filter(|c| !c.contains("://") && !c.starts_with("git@"));
                context.and_then(|c| {
                    newer_in_context(&mdir.join(&c), &full, mdir).map(|f| {
                        format!(
                            "{} of its build context {c} changed after fetch-images.sh built the \
                             file",
                            f.display()
                        )
                    })
                })
            }
        };
        if let Some(why) = why {
            out.push(format!(
                "{} may not be the build of {tag} for linux/{pk} any more: {why}, and this build \
                 uses the old image. To build it again (Docker's cache keeps an unchanged image) \
                 and re-pin it: {cmd}",
                full.display()
            ));
        }
    }
    out
}

/// The most entries [`newer_in_context`] looks at: a larger build context is not compared.
const CONTEXT_ENTRIES: usize = 100_000;

/// Milestone 488 (tentative number): a file of the build context `ctx` that changed after the
/// image file `image` was made (its modification time is later), or None. It leaves out `.git`,
/// the paths that the context's `.dockerignore` names (its plain patterns, `*`, `?` and `**`;
/// a `!` line is not followed), and hydo's own files in the manifest's folder `mdir` (the
/// images, `hydo-out`, and the files whose names start with `hydo` or `fetch-images`). A
/// context of more than [`CONTEXT_ENTRIES`] entries gives None.
pub fn newer_in_context(ctx: &Path, image: &Path, mdir: &Path) -> Option<std::path::PathBuf> {
    let mtime = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let made = if image.is_dir() {
        [image.to_path_buf(), image.join("index.json")]
            .iter()
            .filter_map(|p| mtime(p))
            .max()?
    } else {
        mtime(image)?
    };
    let ctx = ctx.canonicalize().ok()?;
    let mdir = mdir.canonicalize().ok()?;
    let ignore: Vec<String> = std::fs::read_to_string(ctx.join(".dockerignore"))
        .unwrap_or_default()
        .lines()
        .map(|l| {
            l.trim()
                .trim_start_matches("./")
                .trim_end_matches('/')
                .to_string()
        })
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('!'))
        .collect();
    let ours = |p: &Path| -> bool {
        p.strip_prefix(&mdir).ok().is_some_and(|r| {
            let first = r
                .components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .unwrap_or_default();
            r.components().count() > 0
                && (first == "images"
                    || first == "hydo-out"
                    || first.starts_with("hydo")
                    || first.starts_with("fetch-images"))
        })
    };
    let mut stack = vec![ctx.clone()];
    let mut seen = 0usize;
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut names: Vec<_> = rd.filter_map(Result::ok).map(|e| e.path()).collect();
        names.sort();
        for p in names {
            seen += 1;
            if seen > CONTEXT_ENTRIES {
                return None;
            }
            let rel = p
                .strip_prefix(&ctx)
                .map(|r| r.to_string_lossy().into_owned())
                .unwrap_or_default();
            if rel == ".git" || ours(&p) || ignore.iter().any(|g| ignored(g, &rel)) {
                continue;
            }
            let Ok(md) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if md.is_dir() {
                stack.push(p);
            } else if md.modified().is_ok_and(|t| t > made) {
                return Some(p);
            }
        }
    }
    None
}

/// Whether the `.dockerignore` pattern `g` names the context's relative path `rel` or a folder
/// above it.
fn ignored(g: &str, rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    (1..=parts.len()).any(|n| glob(g, &parts[..n].join("/")))
}

/// A `.dockerignore` pattern: `*` and `?` within one path element, `**` across elements.
fn glob(g: &str, s: &str) -> bool {
    fn go(g: &[u8], s: &[u8]) -> bool {
        match g.first() {
            None => s.is_empty(),
            Some(b'*') if g.get(1) == Some(&b'*') => {
                let rest = if g.get(2) == Some(&b'/') {
                    &g[3..]
                } else {
                    &g[2..]
                };
                (0..=s.len()).any(|i| go(rest, &s[i..]))
            }
            Some(b'*') => (0..=s.len())
                .take_while(|&i| i == 0 || s[i - 1] != b'/')
                .any(|i| go(&g[1..], &s[i..])),
            Some(b'?') => !s.is_empty() && s[0] != b'/' && go(&g[1..], &s[1..]),
            Some(c) => s.first() == Some(c) && go(&g[1..], &s[1..]),
        }
    }
    go(g.as_bytes(), s.as_bytes())
}

const BUILD_USAGE: &str =
    "hydo-fetch-image build -- build one image of a Compose `build:` service and check it
against its pin (fetch-images.sh calls it).

    hydo-fetch-image build [--docker CLI] [--accept 0|1] <x86_64|arm64> <out> <tag> <lock> <ref>
                     -- <docker build arguments>

It runs `<cli> build --platform linux/<arch> -t <tag> <arguments>` and `<cli> save`, reads the
digest of the saved image, and compares it with the lock file's pin for <ref>. When <out> is
there, it builds first and compares the build's image (`<cli> image inspect`) with the file: the
same image (Docker's cache gives it for unchanged sources), a build that cannot be compared, or
no Docker CLI keeps the file and exits 0; another image is saved and compared with the pin. The same digest,
or no pin yet (then it is recorded), puts the file at <out>. Another digest keeps the new file at
<out>.rebuilt and exits 1, unless --accept 1 (fetch-images.sh: HYDO_ACCEPT_REBUILD=1) takes it
and re-pins. Exit status 3: no Docker CLI could build.
";

/// `hydo-fetch-image build ...`: the exit status.
pub fn build_main(a: &[String]) -> i32 {
    let mut docker: Option<String> = None;
    let mut accept = false;
    let mut pos: Vec<String> = Vec::new();
    let mut i = 0;
    while i < a.len() {
        match a[i].as_str() {
            "--docker" | "--accept" if i + 1 < a.len() => {
                if a[i] == "--docker" {
                    docker = Some(a[i + 1].clone());
                } else {
                    accept = a[i + 1] == "1";
                }
                i += 2;
            }
            "--" => {
                i += 1;
                break;
            }
            x => {
                pos.push(x.to_string());
                i += 1;
            }
        }
    }
    let args: Vec<String> = a[i..].to_vec();
    if pos.len() != 5 || !matches!(pos[0].as_str(), "x86_64" | "arm64") || args.is_empty() {
        eprint!("{BUILD_USAGE}");
        return 2;
    }
    let (arch, out, tag, lock, rf) = (&pos[0], &pos[1], &pos[2], &pos[3], &pos[4]);
    let p = "fetch-images.sh";
    let there = Path::new(out).exists();
    let d = match find_docker(docker.as_deref()) {
        Docker::Found(d) => d,
        // Milestone 488 (tentative number): a file that is there is used without a Docker
        _ if there => {
            eprintln!(
                "{p}: {out} is there; no Docker CLI answers, so it is not built again to see \
                 whether its sources changed"
            );
            return 0;
        }
        other => {
            eprintln!(
                "{p}: {out} is built locally (build:), but {}. Or make the file yourself: {}",
                docker_hint(&other),
                by_hand(arch, tag, &args, out)
            );
            return 3;
        }
    };
    // Milestone 488 (tentative number): a file that is there is built again, and Docker's build
    // cache gives the same image when the build context, the Dockerfile and the base image are
    // the same. Before, the script skipped a file that was there, and a change of the service's
    // sources left the old image in the file, which `hydo build` used without a word.
    let mut built = false;
    if there {
        let pk = plat_key(arch);
        if let Err(e) = build_only(p, &d, ".", arch, tag, &args) {
            eprintln!("{p}: {out} is there and kept; building {tag} again failed: {e}");
            return 0;
        }
        match freshness(&d, arch, out, tag) {
            Fresh::Same(id) => {
                eprintln!("{p}: {out}: the build of {tag} for linux/{pk} gives {id}, as built");
                return 0;
            }
            Fresh::Unknown(why) => {
                eprintln!(
                    "{p}: {out} is there and kept; it is not compared with the new build of \
                     {tag}: {why}"
                );
                return 0;
            }
            Fresh::Other(id) => eprintln!(
                "{p}: {out} is not the build of {tag} for linux/{pk} any more: the build gives \
                 {id}, because its sources, its Dockerfile or its base image changed after the \
                 file was built. Saving it again"
            ),
        }
        built = true;
    }
    let made = if built {
        save_built(&d, ".", arch, tag, out)
    } else {
        build(p, &d, ".", arch, tag, &args, out)
    };
    let (part, info) = match made {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{p}: {tag} for {arch}: {e}");
            return 1;
        }
    };
    check_pin(&BUILT, p, &part, &info, arch, out, tag, lock, rf, accept)
}

/// What [`check_pin`] says of a file: how it was made and how its lock entry is marked.
pub struct Made {
    /// The lock entry's flag (`local_build`, `from_docker`).
    flag: &'static str,
    /// `built`, `saved from the local Docker`.
    verb: &'static str,
    /// `built to`, `saved from the local Docker as` (before a digest).
    to: &'static str,
    /// Why the bytes can change.
    why: &'static str,
    /// What the lock pins when the flag is missing.
    other: &'static str,
}

/// A Compose `build:` service's image (M214).
pub const BUILT: Made = Made {
    flag: "local_build",
    verb: "built",
    to: "built to",
    why: "its sources, its base image, or a build that is not reproducible",
    other: "a registry image, not a local build",
};

/// An image saved from the local Docker (`--from-docker`, Milestone 320).
pub const SAVED: Made = Made {
    flag: "from_docker",
    verb: "saved from the local Docker",
    to: "saved from the local Docker as",
    why: "the local Docker holds another image under that name: pulled again, or built again",
    other: "an image of another kind, not one saved from the local Docker",
};

/// Compare the made file `part` (its platform entry `info`) with the lock file's pin for `rf`,
/// and put it at `out`: the same digest, or no pin yet (then recorded). Another digest keeps the
/// file at `<out>.rebuilt` and gives 1, unless `accept` re-pins it. The exit status.
#[allow(clippy::too_many_arguments)]
pub fn check_pin(
    m: &Made,
    p: &str,
    part: &str,
    info: &Y,
    arch: &str,
    out: &str,
    tag: &str,
    lock: &str,
    rf: &str,
    accept: bool,
) -> i32 {
    let (verb, to) = (m.verb, m.to);
    let pk = plat_key(arch);
    let got = pstr(info.getn("digest"));
    let mut doc = std::fs::read(lock)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .map(|v| from_json(&v))
        .filter(Y::is_map)
        .unwrap_or_else(|| Y::Map(vec![(Y::s("generated_by"), Y::s(crate::GENERATED_BY))]));
    let mut images = doc
        .get("images")
        .filter(|v| v.is_map())
        .cloned()
        .unwrap_or(Y::Map(Vec::new()));
    let entry = images.get(rf).cloned();
    if let Some(e) = &entry {
        if !e.getn(m.flag).truthy() {
            eprintln!(
                "{p}: {lock} pins {rf} as {}; run hydo compose again",
                m.other
            );
            let _ = std::fs::remove_file(part);
            return 1;
        }
    }
    let old = entry
        .as_ref()
        .and_then(|e| e.getn("platforms").get(pk))
        .cloned();
    let settings = |x: &Y| x.getn("config").clone();
    let mut repin = false;
    match &old {
        Some(o) if pstr(o.getn("digest")) == got => {
            eprintln!("{p}: {out}: {verb} {tag} for linux/{pk}, {got}, as pinned in {lock}");
        }
        Some(o) => {
            let want = pstr(o.getn("digest"));
            let same = settings(o) == settings(info);
            let what = if same {
                "its settings (entrypoint, command, environment, ports, healthcheck, volumes, user) are the same"
            } else {
                "its settings (entrypoint, command, environment, ports, healthcheck, volumes, user) changed too"
            };
            if !accept {
                let kept = format!("{out}.rebuilt");
                let _ = std::fs::remove_file(&kept);
                let _ = std::fs::remove_dir_all(&kept);
                if let Err(e) = place(part, &kept) {
                    eprintln!("{p}: {e}");
                    return 1;
                }
                eprintln!(
                    "{p}: {tag} for linux/{pk} {to} {got}, but {lock} pins {want}: the image's \
                     bytes changed ({}), and {what}. The new file is {kept}; {out} is not made. To \
                     use it: HYDO_ACCEPT_REBUILD=1 sh fetch-images.sh (it re-pins {rf} in {lock})",
                    m.why
                );
                return 1;
            }
            eprintln!(
                "{p}: {tag} for linux/{pk} {to} {got}, not the pinned {want}; accepted \
                 (HYDO_ACCEPT_REBUILD=1) and re-pinned in {lock}; {what}"
            );
            if !same {
                eprintln!("{p}: run hydo compose again, so that hydo.yaml follows the image's new settings");
            }
            repin = true;
        }
        None => {
            eprintln!("{p}: {out}: {verb} {tag} for linux/{pk}, {got}; pinned in {lock}");
            if entry.is_none() {
                eprintln!("{p}: run hydo compose again, so that hydo.yaml takes the image's settings (its HEALTHCHECK, EXPOSE and VOLUME)");
            }
            repin = true;
        }
    }
    if let Err(e) = place(part, out) {
        eprintln!("{p}: {e}");
        return 1;
    }
    // a build an earlier run kept aside is answered by this one
    let kept = format!("{out}.rebuilt");
    let _ = std::fs::remove_file(&kept);
    let _ = std::fs::remove_dir_all(&kept);
    if repin {
        let mut e = match entry {
            Some(e) => e,
            None => match crate::file_entry(rf, m.flag) {
                Ok(e) => e,
                Err(x) => {
                    eprintln!("{p}: {x}");
                    return 1;
                }
            },
        };
        let mut plats = e
            .get("platforms")
            .filter(|v| v.is_map())
            .cloned()
            .unwrap_or(Y::Map(Vec::new()));
        plats.set(Y::s(pk), info.clone());
        e.set(Y::s("platforms"), plats);
        images.set(Y::s(rf), e);
        doc.set(Y::s("images"), images);
        if let Err(x) = std::fs::write(lock, dumps_indent1_sorted(&doc) + "\n") {
            eprintln!("{p}: {lock}: {x}");
            return 1;
        }
    }
    0
}
