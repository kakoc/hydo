#!/usr/bin/env bash
# The hvx safety net from the Mac (Milestone 97; how-to in hv/hvx/SAFETY.md).
#
#   safety.sh build       on the bare-metal machine: debug kernel, hvx.ko for it + tests +
#                         reproducers (bundle "debug"), the unfixed module of main (bundle
#                         "debug-orig"), syzkaller, the fuzzing image
#   safety.sh runner [debug|smoke|both] [MIN]
#                         the run steps on GitHub's runners with an Intel CPU (Milestone 465):
#                         the bundles built on the bare-metal machine go to a temporary branch,
#                         runner.yml boots them there; the results land in $SAFETY_RESULTS.
#                         Each debug job runs every bundle on one host, so that the bundles are
#                         compared on one CPU model; SAFETY_REPS debug jobs (default 1);
#                         SAFETY_CPU=6975P-C: only hosts whose CPU model names it
#   safety.sh push        copy the build outputs to the build machine (the other run machine)
#   safety.sh debug [t,t] on the build machine: boot the debug kernel, run tests, report splats
#   safety.sh smoke [MIN] on the build machine: bounded syzkaller smoke run (default 20 min)
#   safety.sh campaign HOURS [N] | status | stop      the long syzkaller campaign (build machine)
#   safety.sh side        prove a module change inert on the bare-metal machine (side-check.sh)
#
# The bare-metal machine only builds (it never boots a VM: KVM there would turn VMX on next to
# the shared hvx module); the run steps need nested KVM on Intel: the build machine, or a GitHub
# runner. Each machine keeps the files in ~/$SAFETY_TREE (default hydo-safety). Both machines
# are reached through machines.local.sh (tools/machines.sh).
set -euo pipefail
. "$(cd "$(dirname "$0")/../../.." && pwd)/tools/machines.sh"
HERE="$(cd "$(dirname "$0")" && pwd)"
HVX="$(cd "$HERE/.." && pwd)"
ROOT="$(cd "$HVX/.." && pwd)"
STAGE=${SAFETY_STAGE:-/tmp/hydo-safety-stage}
T=${SAFETY_TREE:-hydo-safety}	# the folder in the home of each machine
RS="SAFETY=\$HOME/$T JOBS=${JOBS:-6}"	# the environment of every remote step

on_build() { need_bare_metal; on_bare_metal "$@"; }
on_run() { need_build_machine; on_build_machine "$@"; }
sync_src() {	# build | run
  if [ "$1" = build ]; then need_bare_metal; on_bare_metal "mkdir -p ~/$T/src"; H=$BARE_METAL
  else need_build_machine; on_build_machine "mkdir -p ~/$T/src"; H=$BUILD_MACHINE; fi
  rsync -az --exclude 'dist/out' --exclude 'dist/assets' --exclude '*.img' "$HVX/" "$H:$T/src/hvx/"
}

# runner: the bundles of $SAFETY_BUNDLES (default "debug") go to GitHub's runners through a
# temporary orphan branch tmp-safety-<time>: runner.yml as its only workflow (so no other
# workflow of the repository runs), the scripts of hv/hvx/safety, and the build outputs as one
# zstd tar in parts of 90 MB (GitHub refuses a file above 100 MB). Each job needs an Intel host;
# a job that gets an AMD host fails at once, and this script runs the failed jobs again (up to
# RUNNER_TRIES attempts in all, or until RUNNER_MIN_OK jobs passed). With SAFETY_CPU a job also
# fails at once on a host whose CPU model does not name it (Milestone 502, tentative number: a
# change of the PMU clock's tests needs the 6975P-C, whose PMU is not exact). The branch is
# deleted at the end, also after a failure.
# The jobs: SAFETY_REPS debug jobs (default 1), each running every bundle in turn on its host
# (the nested VMX features differ between the runners' CPU models, so a module change is
# compared with its baseline on the same host), and one smoke job per bundle.
runner() {
  local what=${1:-both} min=${2:-20} bundles=${SAFETY_BUNDLES:-debug} tries=${RUNNER_TRIES:-8}
  local reps=${SAFETY_REPS:-1} repo branch w b r m run att st concl n res idx tree commit
  need_bare_metal
  { command -v gh && command -v zstd; } > /dev/null || { echo "runner: needs gh and zstd" >&2; exit 2; }
  repo=${SAFETY_REPO:-$(gh repo view --json nameWithOwner -q .nameWithOwner)}
  branch=tmp-safety-$(date -u +%Y%m%d%H%M%S)
  w="$STAGE/runner"; res=${SAFETY_RESULTS:-$STAGE/results/$branch}
  rm -rf "$w"; mkdir -p "$w/files" "$w/tree/parts" "$w/tree/.github/workflows" "$w/tree/hv/hvx" "$res"
  # 1. the build outputs the runs need (the fuzzing image is made on the runner, so its login key
  #    never leaves the runner)
  local inc=(--include='/kbuild/' --include='/kbuild/vmlinux' --include='/kbuild/bzImage' --include='/kbuild/.config'
       --include='/bin/' --include='/bin/busybox'
       --include='/syzkaller/' --include='/syzkaller/bin/' --include='/syzkaller/bin/syz-manager'
       --include='/syzkaller/bin/linux_amd64/***')
  for b in $bundles; do
    inc+=(--include="/$b/" --include="/$b/bzImage" --include="/$b/initramfs.cpio.gz" --include="/$b/hvx.ko"
          --include="/$b/mod/" --include="/$b/mod/hvx.ko")
  done
  rsync -azS "${inc[@]}" --exclude='*' "$BARE_METAL:$T/" "$w/files/"
  for b in $bundles; do
    [ -f "$w/files/$b/initramfs.cpio.gz" ] || { echo "runner: no bundle $b in ~/$T on the bare-metal machine" >&2; exit 1; }
  done
  # COPYFILE_DISABLE: macOS's tar would add an AppleDouble file ._x beside each file with
  # extended attributes, and syz-manager reads every file of a module_obj folder as an ELF
  COPYFILE_DISABLE=1 tar -C "$w/files" --exclude='._*' -cf - . | zstd -q -T0 -19 | split -b 90m - "$w/tree/parts/bundle.tar.zst."
  rsync -a --exclude 'kernel' --exclude 'onbox' --exclude 'repro' "$HERE/" "$w/tree/hv/hvx/safety/"
  # 2. the workflow: one job per step and bundle
  m=""
  case $what in debug|both)
    for r in $(seq 1 "$reps"); do m="$m{step: debug, bundle: '$bundles', name: debug-$r}, "; done ;;
  esac
  case $what in smoke|both)
    for b in $bundles; do m="$m{step: smoke, bundle: $b, name: smoke-$b}, "; done ;;
  esac
  [ -n "$m" ] || { echo "runner: debug, smoke or both" >&2; exit 2; }
  sed -e "s|__BRANCH__|$branch|" -e "s|__MATRIX__|[${m%, }]|" -e "s|__SMOKE_MIN__|$min|" -e "s|__CPU__|${SAFETY_CPU:-}|" \
    "$HERE/runner.yml" > "$w/tree/.github/workflows/$branch.yml"
  echo "runner: $(du -sh "$w/tree/parts" | cut -f1) of bundles ($bundles), branch $branch, results in $res"
  # 3. the orphan commit, through an index of its own, pushed
  idx="$w/index"
  GIT_INDEX_FILE="$idx" git -C "$ROOT" --work-tree="$w/tree" add -A -f .
  tree=$(GIT_INDEX_FILE="$idx" git -C "$ROOT" write-tree)
  commit=$(git -C "$ROOT" commit-tree "$tree" -m "hvx safety net on GitHub's runners (temporary branch, deleted after the run)")
  # the trap runs when the script exits, after this function's locals are gone: expand now
  trap "git -C '$ROOT' push -q origin --delete '$branch' 2>/dev/null && echo 'runner: branch $branch deleted' || true" EXIT
  git -C "$ROOT" push -q origin "$commit:refs/heads/$branch"
  # 4. the run; its failed jobs (AMD hosts) again; at most 6 hours per attempt
  run=""
  for _ in $(seq 1 30); do
    run=$(gh run list -R "$repo" --branch "$branch" -L 1 --json databaseId -q '.[0].databaseId')
    [ -n "$run" ] && break; sleep 10
  done
  [ -n "$run" ] || { echo "runner: no run started on $branch" >&2; exit 1; }
  echo "runner: run $run ($(gh run view "$run" -R "$repo" --json url -q .url))"
  for att in $(seq 1 "$tries"); do
    n=0
    while :; do
      st=$(gh run view "$run" -R "$repo" --json status -q .status 2>/dev/null || echo unknown)
      [ "$st" = completed ] && break
      n=$((n + 1)); [ $n -le 2200 ] || { echo "runner: run $run not done after 6 hours" >&2; exit 1; }
      sleep 10
    done
    concl=$(gh run view "$run" -R "$repo" --json conclusion -q .conclusion)
    gh run view "$run" -R "$repo" --json jobs -q '.jobs[] | "  " + .name + ": " + .conclusion'
    [ "$concl" = success ] && break
    # RUNNER_MIN_OK: enough jobs got an Intel host (of SAFETY_REPS debug jobs, two hosts may do)
    n=$(gh run view "$run" -R "$repo" --json jobs -q '[.jobs[] | select(.conclusion == "success")] | length')
    [ -n "${RUNNER_MIN_OK:-}" ] && [ "$n" -ge "$RUNNER_MIN_OK" ] && { echo "runner: $n jobs had an Intel host"; break; }
    [ "$att" -lt "$tries" ] || { echo "runner: jobs still without an Intel host after $tries attempts" >&2; break; }
    echo "runner: attempt $att: the failed jobs again"
    gh run rerun "$run" -R "$repo" --failed
    for _ in $(seq 1 12); do
      [ "$(gh run view "$run" -R "$repo" --json status -q .status)" != completed ] && break; sleep 10
    done
  done
  # 5. the results
  gh run download "$run" -R "$repo" -D "$res" || true
  for f in "$res"/*/summary.txt; do [ -f "$f" ] && { echo "== $(basename "$(dirname "$f")")"; cat "$f"; }; done
  echo "runner: results in $res"
}

cmd=${1:-}; shift || true
case "$cmd" in
build)
  sync_src build
  git -C "$ROOT" show main:hv/hvx/hvx.c > "$STAGE.hvx-main.c"
  rsync -az "$STAGE.hvx-main.c" "$BARE_METAL:$T/src/hvx-main.c"
  on_build "set -e; cd ~/$T/src/hvx/safety; export $RS
    bash build-kernel.sh
    bash build-debug.sh
    DEBUG_OUT=debug-orig HVX_C=\$SAFETY/src/hvx-main.c bash build-debug.sh
    bash syz/build-syzkaller.sh
    bash syz/build-image.sh"
  ;;
runner)   runner "$@" ;;
push)
  need_bare_metal; need_build_machine
  mkdir -p "$STAGE"
  rsync -azS --delete --include='/debug/***' --include='/debug-orig/***' --include='/kbuild/' \
    --include='/kbuild/vmlinux' --include='/kbuild/bzImage' --include='/kbuild/.config' \
    --include='/syz/' --include='/syz/image-*.ext4' --include='/syz/id_syz*' \
    --include='/syzkaller/' --include='/syzkaller/bin/***' --exclude='*' \
    "$BARE_METAL:$T/" "$STAGE/"
  sync_src run
  rsync -azS "$STAGE/" "$BUILD_MACHINE:$T/"
  ;;
debug)    sync_src run; on_run "$RS bash ~/$T/src/hvx/safety/run-debug.sh ${1:-}" ;;
smoke)    sync_src run; on_run "$RS bash ~/$T/src/hvx/safety/syz/campaign.sh smoke ${1:-20}" ;;
campaign) sync_src run; on_run "$RS bash ~/$T/src/hvx/safety/syz/campaign.sh start ${1:-10} ${2:-4}" ;;
status|stop) on_run "$RS bash ~/$T/src/hvx/safety/syz/campaign.sh $cmd" ;;
side)     "$HERE/side-check.sh" "${1:-all}" ;;
*) sed -n '2,20p' "$0"; exit 2 ;;
esac
