//! `hydo inspect stacks` (Milestone 383, docs/design/inspect-stacks.md): every guest thread's
//! stack at the session's stop. The engine writes the stop's state to a file (`DUMP`, which only
//! reads the guest), and `hydo_contracts::stacks` reads it with the guest kernel's `System.map`
//! and the image's own programs.

use super::Problem;
use hydo_results::InspectStacks;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Where this process's engine runs, for the reading: the image, the guest kernel, and a folder
/// for the dump. `machine()` sets it.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub image: PathBuf,
    pub kernel: PathBuf,
    pub dir: PathBuf,
}

static ENV: Mutex<Option<Env>> = Mutex::new(None);

pub fn set_env(e: Env) {
    if let Ok(mut g) = ENV.lock() {
        *g = Some(e);
    }
}

fn env() -> Option<Env> {
    ENV.lock().ok().and_then(|g| g.clone())
}

/// The file the engine writes the stop's state to.
pub fn dump_path() -> PathBuf {
    env()
        .map(|e| e.dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("stacks.dump")
}

/// The `System.map` of a guest kernel: `--kernel-map`, or beside the kernel as
/// `<kernel>.System.map` or `System.map`.
pub fn kernel_map(kernel: &Path, given: Option<&str>) -> Result<String, Problem> {
    let mut tried = Vec::new();
    let mut cands: Vec<PathBuf> = given.map(PathBuf::from).into_iter().collect();
    if given.is_none() {
        let mut k = kernel.as_os_str().to_owned();
        k.push(".System.map");
        cands.push(PathBuf::from(k));
        if let Some(d) = kernel.parent() {
            cands.push(d.join("System.map"));
        }
    }
    for c in cands {
        match std::fs::read_to_string(&c) {
            Ok(s) => return Ok(s),
            Err(_) => tried.push(c.display().to_string()),
        }
    }
    Err(Problem::new(
        "refused",
        format!(
            "no System.map of the guest kernel {} (looked at {}); the stacks need the kernel's \
             symbols",
            kernel.display(),
            tried.join(", ")
        ),
        vec![format!(
            "hydo inspect stacks <session> --kernel-map <the System.map of {}>",
            kernel.display()
        )],
    ))
}

/// The layouts of a guest kernel that keeps no BTF in its image (the KVM engine's kernels), as
/// raw BTF: `--kernel-btf`, or `<kernel>.btf` beside the kernel (hv/kvm/linux/kernel-symbols.nix
/// makes it). None: the kernel's own BTF, which the reading takes from guest memory (hvx).
pub fn kernel_btf(kernel: &Path, given: Option<&str>) -> Result<Option<Vec<u8>>, Problem> {
    if let Some(g) = given {
        return std::fs::read(g).map(Some).map_err(|e| {
            Problem::new(
                "refused",
                format!("--kernel-btf {g}: {e}"),
                vec![format!(
                    "hydo inspect stacks <session> --kernel-btf <the .btf of {}>",
                    kernel.display()
                )],
            )
        });
    }
    let mut k = kernel.as_os_str().to_owned();
    k.push(".btf");
    Ok(std::fs::read(PathBuf::from(k)).ok())
}

pub use hydo_contracts::stacks::{find_program, root_of};

/// The options of a `stacks` call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Opts {
    pub pid: Option<u64>,
    pub kernel_threads: bool,
    pub kernel_map: Option<String>,
    /// `--kernel-btf`: the kernel's layouts as raw BTF.
    pub kernel_btf: Option<String>,
    /// `GUEST=HOST` pairs.
    pub programs: Vec<(String, String)>,
    pub max_frames: u64,
}

/// Read the dump the engine wrote, then remove it.
pub fn read(o: &Opts) -> Result<InspectStacks, Problem> {
    let e = env().ok_or_else(|| Problem::new("engine", "no engine for the stacks", vec![]))?;
    let dump = dump_path();
    let map = kernel_map(&e.kernel, o.kernel_map.as_deref())?;
    let btf = kernel_btf(&e.kernel, o.kernel_btf.as_deref())?;
    let root = root_of(&e.image);
    let find = |g: &str| find_program(root.as_deref(), &o.programs, g);
    let inp = hydo_contracts::stacks::Inputs {
        kernel_map: &map,
        kernel_btf: btf.as_deref(),
        find_program: &find,
        pid: o.pid,
        kernel_threads: o.kernel_threads,
        max_frames: o.max_frames as usize,
    };
    let r = hydo_contracts::stacks::read(&dump, &inp);
    let _ = std::fs::remove_file(&dump);
    let mut s = r.map_err(|m| Problem::new("engine", m, vec![]))?;
    if root.is_none() && o.programs.is_empty() {
        s.notes.push(format!(
            "the image's root tree ({}) is not beside it, so the programs' frames are named only \
             with --program GUEST=HOST",
            e.image.display()
        ));
    }
    Ok(s)
}

/// Milestone 466: `hydo inspect stacks <run dir> --at end` of a run that the engine ended (a
/// SPIN, its exit budget, its time limit). Such a run has no stop where the verdict was given,
/// so no replay can reach its end; the run read every thread's stack from the guest's memory
/// where the engine ended it (`stacks-at-end.json`). None: the run has no such file, or it has
/// an end where a replay reads.
pub fn at_engine_end(dir: &Path, o: &Opts) -> Option<Result<hydo_results::Inspect, Problem>> {
    let file = dir.join(hydo_control::resources::STACKS_AT_END);
    if !file.is_file() {
        return None;
    }
    if crate::inspect::drive::Recorded::load(dir)
        .ok()
        .is_some_and(|r| r.end().is_some())
    {
        return None;
    }
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) => {
            return Some(Err(Problem::new(
                "engine",
                format!("{}: {e}", file.display()),
                vec![],
            )))
        }
    };
    let mut a: hydo_results::Inspect = match serde_json::from_str(&text) {
        Ok(a) => a,
        Err(e) => {
            return Some(Err(Problem::new(
                "engine",
                format!("{}: {e}", file.display()),
                vec![],
            )))
        }
    };
    if let Some(s) = a.stacks.as_mut() {
        if let Some(pid) = o.pid {
            s.threads.retain(|t| t.pid == pid);
            s.goroutines.retain(|g| g.pid == pid);
            s.locks.retain(|l| l.pid == pid);
        }
        let n = o.max_frames as usize;
        for t in &mut s.threads {
            t.user.truncate(n);
            t.kernel.truncate(n);
        }
        for g in &mut s.goroutines {
            g.frames.truncate(n);
        }
    }
    if o.kernel_threads {
        a.notes.push(
            "the reading where the engine ended the run keeps the user threads; `vcpus` names \
             the task of each vCPU, a kernel thread's too"
                .into(),
        );
    }
    if !o.programs.is_empty() || o.kernel_map.is_some() || o.kernel_btf.is_some() {
        a.notes.push(
            "--program, --kernel-map and --kernel-btf take effect at a stop that a replay \
             reaches; this reading was made with the image's own files when the engine ended \
             the run"
                .into(),
        );
    }
    a.cost = Some(hydo_results::InspectCost {
        wall_ms: 0,
        stops: 0,
    });
    Some(Ok(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_found_by_pair_path_and_name() {
        let d = std::env::temp_dir().join(format!("hydo-stacks-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("usr/bin")).unwrap();
        std::fs::create_dir_all(d.join("oci/svc/app")).unwrap();
        std::fs::write(d.join("usr/bin/bank"), b"x").unwrap();
        std::fs::write(d.join("oci/svc/app/server"), b"x").unwrap();
        let pairs = vec![("/opt/x".to_string(), "/host/x".to_string())];
        assert_eq!(
            find_program(None, &pairs, "/oci/svc/opt/x").as_deref(),
            Some("/host/x")
        );
        assert_eq!(
            find_program(Some(&d), &pairs, "/opt/x").as_deref(),
            Some("/host/x")
        );
        assert!(find_program(Some(&d), &[], "/usr/bin/bank")
            .unwrap()
            .ends_with("usr/bin/bank"));
        assert!(find_program(Some(&d), &[], "/app/server")
            .unwrap()
            .ends_with("oci/svc/app/server"));
        assert_eq!(find_program(Some(&d), &[], "/nope"), None);
        assert_eq!(
            root_of(Path::new("/a/.hydo/explore-x-disk.img")),
            None,
            "no tree beside it"
        );
        // the Mac engine's image is the initramfs; its tree is beside it too
        std::fs::create_dir_all(d.join("explore-y-arm64-root")).unwrap();
        assert_eq!(
            root_of(&d.join("explore-y-arm64.cpio.gz")),
            Some(d.join("explore-y-arm64-root"))
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Milestone 466: a run that the engine ended answers `--at end` from the stacks it read
    /// there, with `--pid` and `--frames` applied.
    #[test]
    fn a_run_that_the_engine_ended_answers_from_its_stacks_at_end() {
        use hydo_results::{Inspect, InspectStacks, RunPoint, StackFrame, StackThread};
        let d = std::env::temp_dir().join(format!("hydo-stacks-end-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let o = Opts {
            max_frames: 1,
            pid: Some(7),
            ..Opts::default()
        };
        assert!(at_engine_end(&d, &o).is_none(), "no file, no answer");
        let fr = |f: &str| StackFrame {
            pc: "0x1".into(),
            function: Some(f.into()),
            how: "cfi".into(),
            ..StackFrame::default()
        };
        let th = |pid: u64, tid: u64| StackThread {
            pid,
            tid,
            comm: "mysqld".into(),
            state: "running".into(),
            user: vec![fr("IB_thread::start"), fr("log_start_background_threads")],
            ..StackThread::default()
        };
        let doc = Inspect {
            op: "stacks".into(),
            at: Some(RunPoint {
                point: "boot:812".into(),
                conversation: "boot".into(),
                stop: 812,
                at: Some(99),
            }),
            stacks: Some(InspectStacks {
                engine: "kvm".into(),
                arch: "x86_64".into(),
                threads: vec![th(7, 7), th(7, 9), th(8, 8)],
                ..InspectStacks::default()
            }),
            ..Inspect::default()
        };
        std::fs::write(
            d.join(hydo_control::resources::STACKS_AT_END),
            serde_json::to_string(&doc).unwrap(),
        )
        .unwrap();
        let a = at_engine_end(&d, &o).unwrap().unwrap();
        assert_eq!(a.at.as_ref().unwrap().point, "boot:812");
        let s = a.stacks.unwrap();
        assert_eq!(s.threads.iter().map(|t| t.tid).collect::<Vec<_>>(), [7, 9]);
        assert_eq!(s.threads[0].user.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_map_is_looked_for_beside_the_kernel() {
        let d = std::env::temp_dir().join(format!("hydo-stacks-map-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let k = d.join("bzImage");
        assert!(kernel_map(&k, None).is_err());
        std::fs::write(d.join("bzImage.System.map"), "ffffffff81000000 T _stext\n").unwrap();
        assert!(kernel_map(&k, None).unwrap().contains("_stext"));
        // the layouts beside the kernel, or named
        assert_eq!(kernel_btf(&k, None).unwrap(), None);
        std::fs::write(d.join("bzImage.btf"), b"\x9f\xeb").unwrap();
        assert_eq!(
            kernel_btf(&k, None).unwrap().as_deref(),
            Some(&b"\x9f\xeb"[..])
        );
        assert!(kernel_btf(&k, Some("/nope.btf")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
