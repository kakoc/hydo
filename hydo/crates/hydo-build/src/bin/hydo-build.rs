//! `hydo-build <hydo.yaml> [--set KEY=VALUE ...] [--out NAME] [--build-dir DIR]
//! [--arch x86_64|arm64] [--check] [--print-shell] [--print-init] [--print-world]`: the same
//! command line as hydo/onboard/hydo-build, with the repository's (or a release's) onboard/
//! directory and the host's tools.

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let cfg = hydo_config::Config::process();
    hydo_build::image::set_hvx_dev(cfg.engine.dev());
    // Milestone 505 (tentative number): the KVM engine maps larger disks than hvx's page array
    hydo_build::image::set_file_disk_engine(
        cfg!(target_os = "linux") && cfg.kvm.backend.as_deref() == Some("kvm"),
    );
    let ctx = hydo_build::Ctx::standalone(cfg.build);
    std::process::exit(hydo_build::main(&ctx, &argv));
}
