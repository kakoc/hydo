//! `hydo build`: the manifest compiled into a guest image by the hydo-build crate (M103). One
//! behaviour on both platforms since M107: with no manifest, ./hydo/hydo.yaml; the image goes to
//! ./.hydo for a manifest in a hydo/ folder and to ./hydo-out otherwise (or `--out DIR`); after
//! a build, the `hydo: next:` line. The release patches (the bundled /nix/store closures and the
//! root owners on Linux, the helper VM for mke2fs and the bundled tc on the Mac) are
//! hydo_build::Release. Only the architecture differs: x86_64 images on Linux, arm64 on the Mac.

use crate::ctx::{abspath, die, take, Ctx, Platform, OUT, PROJECT_OUT};
use crate::hvxenv;
use std::path::Path;

/// Where `hydo build` writes: ./.hydo for a manifest in a hydo/ folder, else ./hydo-out.
fn project_out(manifest: &str) -> &'static str {
    let abs = abspath(Path::new(manifest));
    let parent = abs
        .parent()
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().into_owned());
    if parent.as_deref() == Some("hydo") {
        PROJECT_OUT
    } else {
        OUT
    }
}

/// `os.environ.setdefault(k, v)` for the build (the bridge passed these to its subprocess):
/// the release's path where the input's variable is not set.
fn setdefault(i: &mut hydo_config::build::Input, v: &Path) {
    i.set_default(v.to_string_lossy());
}

fn no_print_flag(rest: &[String]) -> bool {
    !rest
        .iter()
        .any(|f| f == "--check" || f == "--print-shell" || f == "--print-init")
}

pub fn cmd_build(ctx: &Ctx, argv: &[String]) -> i32 {
    let mut argv = argv.to_vec();
    if argv.first().is_none_or(|a| a.starts_with('-')) && Path::new("hydo/hydo.yaml").is_file() {
        argv.insert(0, "hydo/hydo.yaml".into());
    }
    if argv.first().is_none_or(|a| a.starts_with('-')) {
        die("usage: hydo build <hydo.yaml> [--out DIR] [--set KEY=VALUE ...]   (no manifest: ./hydo/hydo.yaml)");
    }
    let manifest = argv[0].clone();
    let mut rest = argv[1..].to_vec();
    let arch = if ctx.platform == Platform::Mac {
        "arm64"
    } else {
        "x86_64"
    };
    // Milestone 461 (tentative number): `--set` without `--out` builds into a folder of its own
    // values beside the default build, so every variant keeps its image
    let out_flag = take(&mut rest, "--out");
    let varied = match out_flag {
        Some(_) => Vec::new(),
        None => varied_sets(ctx, &manifest, arch, &rest),
    };
    let out = out_flag.unwrap_or_else(|| {
        let base = project_out(&manifest);
        if varied.is_empty() {
            base.to_string()
        } else {
            crate::runs::params_folder(Path::new(base), &varied)
                .display()
                .to_string()
        }
    });
    let out_dir = out.clone();
    let guest = ctx.guest();
    let mut inputs = ctx.config.build.clone();
    let (release, mut hb_argv) = match ctx.platform {
        Platform::Linux => {
            if rest.iter().any(|a| a == "--arch") {
                die(
                    "this is the x86_64 Linux release; arm64 images are built with the Mac release",
                );
            }
            setdefault(&mut inputs.busybox, &guest.join("busybox"));
            setdefault(&mut inputs.seedrng, &guest.join("hvx_seedrng"));
            setdefault(&mut inputs.fcbin, &guest.join("hydo_fc"));
            setdefault(&mut inputs.agent_bin, &guest.join("hydo-agent"));
            setdefault(&mut inputs.mke2fs, &ctx.p("tools/bin/mke2fs"));
            setdefault(&mut inputs.faketime, &ctx.libexec().join("faketime"));
            setdefault(&mut inputs.modroot, &guest.join("modules"));
            setdefault(&mut inputs.worldbin, &guest.join("hydo-world"));
            setdefault(&mut inputs.worldbin_tls, &guest.join("hydo-world-tls"));
            setdefault(&mut inputs.read_bin, &guest.join("hydo-read"));
            setdefault(&mut inputs.clockbin, &guest.join("hydo-clock"));
            setdefault(&mut inputs.clockbin_words, &guest.join("hydo-clock-words"));
            setdefault(&mut inputs.sql_bin, &guest.join("hydo-sql"));
            setdefault(&mut inputs.drive_bin, &guest.join("hydo-drive"));
            if let Some((_, path)) = hvxenv::tool_env(ctx).into_iter().find(|(k, _)| k == "PATH") {
                std::env::set_var("PATH", path);
            }
            // the staged root's new directories and text files get the same modes for everyone
            // SAFETY: umask only changes this process's file-creation mask.
            unsafe { libc::umask(0o022) };
            (
                hydo_build::Release::Linux {
                    root: ctx.root.clone(),
                },
                vec![manifest, "--build-dir".to_string(), out],
            )
        }
        Platform::Mac => {
            setdefault(&mut inputs.busybox_arm64, &guest.join("busybox"));
            setdefault(&mut inputs.busybox, &guest.join("busybox-applets"));
            setdefault(&mut inputs.mke2fs, &guest.join("mke2fs"));
            setdefault(&mut inputs.faketime, &guest.join("mke2fs"));
            setdefault(&mut inputs.worldbin_arm64, &guest.join("hydo-world"));
            setdefault(
                &mut inputs.worldbin_tls_arm64,
                &guest.join("hydo-world-tls"),
            );
            setdefault(&mut inputs.read_bin_arm64, &guest.join("hydo-read"));
            setdefault(&mut inputs.sql_bin_arm64, &guest.join("hydo-sql"));
            setdefault(&mut inputs.drive_bin_arm64, &guest.join("hydo-drive"));
            setdefault(&mut inputs.arm64_store, &guest.join("tc"));
            setdefault(&mut inputs.fcbin_arm64, &guest.join("hydo_fc"));
            setdefault(&mut inputs.agent_bin_arm64, &guest.join("hydo-agent"));
            // the data disk is formatted in a helper VM by the Mac engine (`hydo-hvm hvm run`),
            // signed with the hypervisor entitlement first (cargo builds it unsigned); a missing
            // engine is reported by the build when it runs it
            let engine = hydo_engine::hvm::program(&ctx.root, &ctx.config.hvm);
            if engine.is_file() {
                let _ = hydo_engine::hvm::ensure_signed(&engine);
            }
            (
                hydo_build::Release::Mac {
                    root: ctx.root.clone(),
                    engine,
                },
                vec![
                    manifest,
                    "--arch".to_string(),
                    "arm64".to_string(),
                    "--build-dir".to_string(),
                    out,
                ],
            )
        }
    };
    // also for --check: the build reads every image service's image, an emulator's too
    if let Err(e) = fetch_emulators(ctx, &hb_argv[0], arch, &rest) {
        die(&e);
    }
    // Milestone 482 (tentative number): an image file saved from the local Docker that the
    // local Docker has built or pulled again since
    for w in hydo_compose::localbuild::stale_warnings(&hb_argv[0], arch) {
        if rest.iter().any(|f| f == "--check") {
            println!("hydo: warning: {w}");
        } else {
            eprintln!("hydo: warning: {w}");
        }
    }
    hb_argv.extend(rest.iter().cloned());
    let bctx = hydo_build::Ctx {
        onboard: ctx.onboard(),
        release,
        inputs,
    };
    // Milestone 451: the disk limit follows the hvx module of HVX_DEV
    hydo_build::image::set_hvx_dev(ctx.config.engine.dev());
    // Milestone 505 (tentative number): the KVM engine and the Mac engine map larger disks.
    // Milestone 535 (tentative number): the engine that `hydo run` takes here, also without
    // HYDO_BACKEND (KVM on a host with /dev/kvm and without the hvx device)
    hydo_build::image::set_file_disk_engine(
        ctx.machine_runs_kvm() || (ctx.platform == Platform::Mac && arch == "arm64"),
    );
    let rc = hydo_build::main(&bctx, &hb_argv);
    // every image is an agent image (M136): hydo run, repro and explore drive it through the host
    // controller (the image's /etc/hydo/control decides; older shell images still run)
    if rc == 0 && no_print_flag(&rest) {
        println!("{}", next_hint(ctx, Path::new(&out_dir), &varied));
    }
    rc
}

/// The `--set KEY=VALUE` values of `rest`, the last of each name.
fn sets_of(rest: &[String]) -> Vec<(String, String)> {
    let mut sets: Vec<(String, String)> = Vec::new();
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if a == "--set" {
            if let Some((k, v)) = it.next().and_then(|kv| kv.split_once('=')) {
                sets.retain(|(n, _)| n != k);
                sets.push((k.to_string(), v.to_string()));
            }
        }
    }
    sets
}

/// Milestone 461 (tentative number): the `--set` values that differ from the manifest's own
/// `params:` values. They name the folder `params-<name>-<value>...` of the build, beside the
/// default build ([`crate::runs::params_folder`]); a value the same as the default's builds the
/// default image. Empty for a build without `--set`, or when the manifest does not load (the
/// build then says why).
fn varied_sets(ctx: &Ctx, manifest: &str, arch: &str, rest: &[String]) -> Vec<(String, String)> {
    let sets = sets_of(rest);
    if sets.is_empty() {
        return sets;
    }
    let opts = hydo_manifest::LoadOptions {
        arch: arch.to_string(),
        sets: Vec::new(),
        onboard_dir: ctx.onboard(),
        version_check_warn: false,
    };
    let Ok(loaded) = hydo_manifest::load_until_images(Path::new(manifest), &opts).0 else {
        return Vec::new();
    };
    differing(&sets, &loaded.params)
}

/// The values of `sets` that `defaults` does not have.
fn differing(sets: &[(String, String)], defaults: &[(String, String)]) -> Vec<(String, String)> {
    sets.iter()
        .filter(|(k, v)| !defaults.iter().any(|(n, d)| n == k && d == v))
        .cloned()
        .collect()
}

/// The `hydo: next:` line after a build. Since 0.3.0 it names the image when the output folder
/// holds more than one (`hydo run` without `--image` then refuses), and on a Linux machine whose
/// only engine is KVM (no `/dev/hvx`, a `/dev/kvm`) it carries `--backend kvm` (without it the
/// commands run hvx, which needs the kernel module and sudo).
fn next_hint(ctx: &Ctx, out: &Path, varied: &[(String, String)]) -> String {
    let (built, _) = crate::runs::image_pattern(ctx);
    let mut imgs: Vec<std::path::PathBuf> = std::fs::read_dir(out)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.to_string_lossy().ends_with(built))
                .collect()
        })
        .unwrap_or_default();
    // the newest is the one this build wrote
    imgs.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    let image = if !varied.is_empty() {
        // Milestone 461: the build of these values, in its own folder
        varied
            .iter()
            .map(|(k, v)| format!("--set {k}={v} "))
            .collect::<String>()
    } else if imgs.len() > 1 {
        imgs.last()
            .map(|p| format!("--image {} ", p.display()))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let kvm_only = ctx.platform == Platform::Linux
        && !ctx.kvm
        && !Path::new("/dev/hvx").exists()
        && Path::new("/dev/kvm").exists();
    let backend = if kvm_only { "--backend kvm " } else { "" };
    format!(
        "hydo: next:  hydo run {backend}{image}\"disk=none | run\"     or     hydo explore {backend}{image}--seeds 1-20"
    )
}

/// The images of the manifest's `emulators:` (Milestone 242) that are not next to it yet, fetched
/// by the digest that this hydo pins (`hydo_manifest::emulators::CATALOG`) into
/// `emulators/<file>-<arch>.docker.tar` beside the manifest, as `hydo-fetch-image` fetches an
/// image service's. A manifest that does not load is left to the build, which says why.
fn fetch_emulators(ctx: &Ctx, manifest: &str, arch: &str, rest: &[String]) -> Result<(), String> {
    let sets = sets_of(rest);
    let opts = hydo_manifest::LoadOptions {
        arch: arch.to_string(),
        sets,
        onboard_dir: ctx.onboard(),
        version_check_warn: true,
    };
    let Ok(loaded) = hydo_manifest::load_until_images(Path::new(manifest), &opts).0 else {
        return Ok(());
    };
    let dir = abspath(Path::new(manifest))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let data = &loaded.manifest.data;
    let mut imgs = hydo_manifest::emulators::images(data, arch);
    // `browser:` (Milestone 253): the Playwright image of the tests' version; the tests' own
    // @playwright/test must be that version, or Playwright finds no browser in the image
    for (img, version, tests) in hydo_manifest::browser::images(data, arch) {
        if tests.is_empty() {
            // browser.explore (Milestone 258): no tests; the walker's playwright-core below
            imgs.push(img);
            continue;
        }
        let pkg = dir
            .join(&tests)
            .join("node_modules/@playwright/test/package.json");
        let have = std::fs::read_to_string(&pkg)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| {
                v.get("version")
                    .and_then(|x| x.as_str())
                    .map(str::to_string)
            });
        match have {
            None => {
                return Err(format!(
                    "browser.tests: {} is missing: run `npm ci` in {} first (the guest has no network, so the tests' node_modules go into the image)",
                    pkg.display(),
                    dir.join(&tests).display()
                ))
            }
            Some(h) if h != version => {
                return Err(format!(
                    "browser: the tests have @playwright/test {h}, and this hydo pins the Playwright image of {version}; install @playwright/test@{version} or set browser.playwright"
                ))
            }
            Some(_) => {}
        }
        imgs.push(img);
    }
    // `browser.explore` (Milestone 258): the walker drives the browser with playwright-core of
    // the image's version, fetched by its pinned sha256 and unpacked into browser/
    if let Some((version, url, sha256, core)) = hydo_manifest::browser::walk_core(data) {
        let out = dir.join(&core);
        if !out.is_dir() {
            eprintln!(
                "hydo: fetching playwright-core {version} for the walk of browser.explore into {}",
                out.display()
            );
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
            }
            hydo_compose::registry::fetch_npm_package(&url, &sha256, &out)
                .map_err(|e| format!("fetching playwright-core: {e}"))?;
        }
    }
    // `browser.screens: compare` (Milestone 254): the references go into the image
    if let Some(r) = hydo_manifest::browser::screens_ref(data) {
        if !dir.join(&r).is_dir() {
            return Err(format!(
                "browser.screens_ref: {} is missing. Record the references first: build with `screens: all`, run a schedule that shows the pages as they should be (for example `disk=none | run`), and copy the run directory's screens/*.png into {}",
                dir.join(&r).display(),
                r
            ));
        }
    }
    for img in imgs {
        let out = dir.join(&img.path);
        if out.exists() {
            continue;
        }
        eprintln!(
            "hydo: fetching the image of {} ({}@{}, {arch}) into {}",
            img.service,
            img.repo,
            img.digest,
            out.display()
        );
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
        let part = out.with_extension("tar.part");
        hydo_compose::registry::fetch_image(
            &img.repo,
            &img.digest,
            &img.tag,
            &part.to_string_lossy(),
        )
        .map_err(|e| format!("fetching the image of {}: {e}", img.service))?;
        std::fs::rename(&part, &out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_names_the_folder_only_when_it_differs_from_the_default() {
        let a = |v: &[&str]| -> Vec<String> { v.iter().map(|s| s.to_string()).collect() };
        let sets = sets_of(&a(&[
            "--set",
            "variant=fixed",
            "--set",
            "count=1",
            "--set",
            "count=20",
        ]));
        assert_eq!(
            sets,
            vec![
                ("variant".to_string(), "fixed".to_string()),
                ("count".to_string(), "20".to_string())
            ],
            "the last value of a name"
        );
        let defaults = vec![
            ("count".to_string(), "20".to_string()),
            ("variant".to_string(), "buggy".to_string()),
        ];
        let d = differing(&sets, &defaults);
        assert_eq!(d, vec![("variant".to_string(), "fixed".to_string())]);
        assert_eq!(
            crate::runs::params_folder(Path::new("hydo-out"), &d),
            Path::new("hydo-out/params-variant-fixed")
        );
        let two = vec![
            ("workers".to_string(), "4".to_string()),
            ("variant".to_string(), "56.0.0".to_string()),
        ];
        assert_eq!(
            crate::runs::params_folder(Path::new(".hydo"), &two),
            Path::new(".hydo/params-variant-56.0.0-workers-4"),
            "the names in order"
        );
        assert!(
            differing(&sets[1..], &defaults).is_empty(),
            "the default build"
        );
    }
}
