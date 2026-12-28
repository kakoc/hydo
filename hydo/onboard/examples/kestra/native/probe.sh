#!/bin/bash
# Kestra on the runner's Docker, without hydo: executions of a flow with a concurrency limit of 1
# from 4 clients while Kestra is killed and PostgreSQL is paused and restarted, then the final check.
cd "$(dirname "$0")/.."
cat > docker-compose.override.yml <<'YML'
services:
  client:
    image: alpine:3.20
    command: sleep infinity
    volumes:
      - ./bin:/x
YML
docker compose up -d 2>&1 | tail -3
P() { docker compose exec -T -e KEC_DIR=/tmp/kec "$@"; }
t0=$(date +%s); until P client /x/kec-amd64 ready >/dev/null 2>&1; do sleep 3; [ $(( $(date +%s) - t0 )) -gt 400 ] && { echo "kestra not ready"; docker compose logs kestra | tail -40; exit 1; }; done
echo "ready after $(( $(date +%s) - t0 )) s"
P client /x/kec-amd64 init 2>&1 | tail -3
loops() { local end=$(( $(date +%s) + $2 ))
  for w in 1 2 3 4; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); { date -u +%T.%3N; P client /x/kec-amd64 exec $1$w$n; date -u +%T.%3N; } > /tmp/k-$1$w$n.out 2>&1; sleep 0.5; done ) & done; }
loops a 170 &
for round in 1 2 3; do
  sleep 15; echo "$(date -u +%T) kill kestra"; docker compose kill -s KILL kestra >/dev/null 2>&1; sleep 5; docker compose start kestra >/dev/null 2>&1
done
sleep 20; echo "$(date -u +%T) pause postgres 25 s"; docker compose pause postgres >/dev/null; sleep 25; docker compose unpause postgres >/dev/null
sleep 15; echo "$(date -u +%T) restart postgres"; docker compose restart postgres >/dev/null 2>&1
sleep 15; echo "$(date -u +%T) stop kestra (graceful)"; docker compose stop -t 30 kestra >/dev/null 2>&1; docker compose start kestra >/dev/null 2>&1
wait; sleep 5
grep -hv "^[0-9][0-9]:" /tmp/k-*.out | cut -c1-140 | sort | uniq -c | sort -rn | head -8
P client /x/kec-amd64 check 2>&1 | tail -14
P client /x/kec-amd64 states 2>&1 | tail -30
docker compose ps
docker compose logs -t kestra 2>&1 | grep -iE "Cannot release|ERROR|WARN|Exception" | grep -v "is queued due" | cut -c1-300 | sort | uniq | tail -40
