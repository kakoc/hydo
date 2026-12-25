#!/bin/bash
# The Dagu probe on a plain Docker host (no hydo): the documented Compose setup, the two DAGs of
# the test client, one trial run, then ten enqueued job runs and a SIGKILL of the container while
# they run and wait; after the restart, each run's status and the number of its effects.
set -u
cd "$(dirname "$0")/.."
export DGC_API=http://localhost:8080 DGC_DIR=/tmp/dgc
docker compose up -d 2>&1 | tail -3
for i in $(seq 1 90); do ./bin/dgc-amd64 ready >/dev/null 2>&1 && break; sleep 2; done
./bin/dgc-amd64 ready && echo ready
x() { docker compose exec -T dagu sh -c "$1"; }
x 'mkdir -p /var/lib/dagu/dags /var/lib/dagu/fx && touch /var/lib/dagu/fx/effects && chmod -R a+rwX /var/lib/dagu/fx'
./bin/dgc-amd64 dagfile job | x 'cat > /var/lib/dagu/dags/job.yaml'
./bin/dgc-amd64 dagfile flaky | x 'cat > /var/lib/dagu/dags/flaky.yaml'
x 'ls -la /var/lib/dagu /var/lib/dagu/dags; id; which sync; cat /etc/os-release | head -2; ps -ef | head -20'
A=(-u hydo:hydo-dagu-pass -H 'Content-Type: application/json')
echo "== GET dags/job"; curl -s "${A[@]}" localhost:8080/api/v1/dags/job | head -c 400; echo
echo "== enqueue trial (params as JSON)"; curl -s -w ' %{http_code}' "${A[@]}" -X POST localhost:8080/api/v1/dags/job/enqueue -d '{"params":"{\"ID\":\"trial\"}","dagRunId":"trial"}'; echo
echo "== enqueue trial2 (params ID=x)"; curl -s -w ' %{http_code}' "${A[@]}" -X POST localhost:8080/api/v1/dags/job/enqueue -d '{"params":"ID=trial2","dagRunId":"trial2"}'; echo
echo "== enqueue trial again (same id)"; curl -s -w ' %{http_code}' "${A[@]}" -X POST localhost:8080/api/v1/dags/job/enqueue -d '{"params":"{\"ID\":\"trial\"}","dagRunId":"trial"}'; echo
sleep 12
echo "== trial status"; curl -s "${A[@]}" localhost:8080/api/v1/dag-runs/job/trial | head -c 1500; echo
./bin/dgc-amd64 status job trial; ./bin/dgc-amd64 status job trial2
echo "== effects"; x 'cat /var/lib/dagu/fx/effects'

echo "== K: ten job runs, then SIGKILL after 3 s"
for i in $(seq 1 10); do HYDO_CMD_ID=$i ./bin/dgc-amd64 enqueue job k$i >/dev/null; done
for i in 1 2; do ./bin/dgc-amd64 enqueue flaky f$i >/dev/null; done
sleep 3
x 'ps -ef | grep -v grep | grep -E "dagu|sleep" | head -20'
docker compose kill -s KILL dagu 2>&1 | tail -1
docker compose start dagu 2>&1 | tail -1
for i in $(seq 1 60); do ./bin/dgc-amd64 ready >/dev/null 2>&1 && break; sleep 2; done
t0=$(date +%s)
prev=""
while [ $(( $(date +%s) - t0 )) -lt 420 ]; do
  cur=$(for i in $(seq 1 10); do printf 'k%s=%s ' $i "$(./bin/dgc-amd64 status job k$i | awk '{print $2}')"; done; for i in 1 2; do printf 'f%s=%s ' $i "$(./bin/dgc-amd64 status flaky f$i | awk '{print $2}')"; done)
  [ "$cur" != "$prev" ] && echo "+$(( $(date +%s) - t0 )) s: $cur"
  prev=$cur
  echo "$cur" | grep -q -E 'queued|running|not_started' || break
  sleep 5
done
echo "== effects after the kill"; x 'sort /var/lib/dagu/fx/effects | uniq -c'
echo "== G: graceful stop (SIGTERM) contrast: ten more runs"
for i in $(seq 1 10); do ./bin/dgc-amd64 enqueue job g$i >/dev/null; done
sleep 3
docker compose stop dagu 2>&1 | tail -1
docker compose start dagu 2>&1 | tail -1
t0=$(date +%s); prev=""
while [ $(( $(date +%s) - t0 )) -lt 300 ]; do
  cur=$(for i in $(seq 1 10); do printf 'g%s=%s ' $i "$(./bin/dgc-amd64 status job g$i | awk '{print $2}')"; done)
  [ "$cur" != "$prev" ] && echo "+$(( $(date +%s) - t0 )) s: $cur"
  prev=$cur
  echo "$cur" | grep -q -E 'queued|running|not_started' || break
  sleep 5
done
echo "== effects at the end"; x 'sort /var/lib/dagu/fx/effects | uniq -c'
echo "== dagu log (all after the kill)"; docker compose logs dagu 2>&1 | grep -v 'level=DEBUG' | cut -c1-260 | tail -80
docker compose down -v 2>&1 | tail -1
