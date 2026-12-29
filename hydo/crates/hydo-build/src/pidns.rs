//! Milestone 558 (tentative number): an image service whose start starts its daemons with
//! `service`, `systemctl`, `invoke-rc.d` or an init script, which hand over to `systemctl` in an
//! image with `/run/systemd/system`. Without `pid_namespace: true` an image service of hydo's
//! guest is a process of the guest after a chroot, so `systemctl` sees process 1 with another
//! root, says `Running in chroot, ignoring command 'start'`, ends with status 0 and starts
//! nothing. QloApps' image started MySQL and Apache so in its entrypoint script, and Apache's port
//! never opened. Docker makes the container's program process 1 of its own PID namespace, where
//! the start works. `hydo build --check` names the script and its line, and `hydo onboard --auto`
//! gives the service `pid_namespace: true`.

use crate::oci::OciService;
use crate::userswitch::{follow_with, shell_words, Tree};

/// The words of the warning that `hydo onboard --auto` looks for.
pub const MARK: &str = "starts its daemons through systemctl";

/// The command of the service's start (`final_cmd`, its words as the launcher runs them) or of
/// the scripts it starts ([`follow_with`]) that hands over to systemctl: (the script, or None for
/// the command itself; the line's number; the command).
pub fn found(
    tree: &dyn Tree,
    final_cmd: &str,
    workdir: &str,
    env: &[(String, String)],
) -> Option<(Option<String>, usize, String)> {
    let words = shell_words(final_cmd).join(" ");
    if let Some((_, c)) = hydo_manifest::oci::systemctl_start(&words) {
        return Some((None, 1, c));
    }
    let ((line, c), chain) = follow_with(tree, final_cmd, workdir, env, &|script| {
        hydo_manifest::oci::systemctl_start(script)
    })?;
    Some((chain.last().cloned(), line, c))
}

/// One warning per image service without `pid_namespace: true` whose start hands over to
/// systemctl ([`found`]), read from the image's layers.
pub fn warnings(oci: &[OciService]) -> Vec<String> {
    let mut out = Vec::new();
    for o in oci
        .iter()
        .filter(|o| !o.pid_namespace && o.version.is_none())
    {
        let Ok(tree) = o.img.tree_view() else {
            continue;
        };
        if let Some(w) = warning(&tree, o) {
            out.push(w);
        }
    }
    out
}

fn warning(tree: &dyn Tree, o: &OciService) -> Option<String> {
    let (script, line, c) = found(tree, &o.final_cmd, &o.workdir, &o.env)?;
    let what = match script {
        Some(p) => format!("its entrypoint script {p} {MARK} (line {line}: `{c}`)"),
        None => format!("its command {MARK} (`{c}`)"),
    };
    Some(format!(
        "services: {}: {what}: systemctl starts nothing for a program that is not process 1 of \
         its own PID namespace (`Running in chroot, ignoring command 'start'`), as an image \
         service of hydo's guest is not. Give the service `pid_namespace: true`, which starts it \
         as process 1 of a PID namespace of its own, as Docker does",
        o.svc
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An image's tree in memory: path → text.
    struct Files(Vec<(&'static str, &'static str)>);

    impl Tree for Files {
        fn file(&self, p: &str) -> Option<crate::oci::ImageFile> {
            self.0
                .iter()
                .find(|(k, _)| *k == p)
                .map(|(k, v)| (k.to_string(), v.as_bytes().to_vec()))
        }
        fn matching(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
    }

    /// QloApps' entrypoint script, a script that its entrypoint starts, a command of the image
    /// that does it itself, and an image that starts Apache's binary.
    #[test]
    fn a_start_through_systemctl_is_found() {
        let env = vec![("PATH".to_string(), "/usr/local/bin:/usr/bin".to_string())];
        let qlo = Files(vec![(
            "/usr/local/bin/qloapps_entrypoint.sh",
            "#!/bin/bash\nset -e\n# start the services\nservice mysql start\nservice apache2 start\nexec \"$@\"\n",
        )]);
        assert_eq!(
            found(
                &qlo,
                "'/usr/local/bin/qloapps_entrypoint.sh' 'tail' '-f' '/dev/null'",
                "/",
                &env
            ),
            Some((
                Some("/usr/local/bin/qloapps_entrypoint.sh".into()),
                4,
                "service mysql start".into()
            ))
        );
        let nested = Files(vec![
            ("/entry.sh", "#!/bin/sh\n/opt/app/start.sh\n"),
            (
                "/opt/app/start.sh",
                "#!/bin/sh\n/etc/init.d/cron start\nexec app\n",
            ),
        ]);
        assert_eq!(
            found(&nested, "'/entry.sh'", "/", &env).map(|x| (x.0, x.2)),
            Some((
                Some("/opt/app/start.sh".into()),
                "/etc/init.d/cron start".into()
            ))
        );
        assert_eq!(
            found(
                &Files(vec![]),
                "'/bin/sh' '-c' 'service nginx start && tail -f /dev/null'",
                "/",
                &env
            ),
            Some((None, 1, "service nginx start".into()))
        );
        let binary = Files(vec![(
            "/entry.sh",
            "#!/bin/sh\n. /etc/apache2/envvars\nexec /usr/sbin/apache2 -DFOREGROUND\n",
        )]);
        assert_eq!(found(&binary, "'/entry.sh'", "/", &env), None);
    }
}
