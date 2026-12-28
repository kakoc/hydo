#!/bin/bash
# Kestra on the runner's Docker, without hydo, one fault at a time: 2 clients start an execution of
# a flow with a concurrency limit of 1 every 3 s for 30 s, the fault comes 10 s in; once every
# execution ended, Kestra's counter of running executions must be 0 and a new execution must run.
cd "$(dirname "$0")/.."
cat > docker-compose.override.yml <<'YML'
services:
  client:
    image: alpine:3.20
    command: sleep infinity
    volumes:
      - ./bin:/x
YML
docker compose up -d 2>&1 | tail -1
P() { docker compose exec -T -e KEC_DIR=/tmp/kec "$@"; }
t0=$(date +%s); until P client /x/kec-amd64 ready >/dev/null 2>&1; do sleep 3; [ $(( $(date +%s) - t0 )) -gt 400 ] && { echo "kestra not ready"; exit 1; }; done
P client /x/kec-amd64 init 2>&1 | tail -3
waitready() { local t=$(date +%s); until P client /x/kec-amd64 ready >/dev/null 2>&1; do sleep 2; [ $(( $(date +%s) - t )) -gt 300 ] && break; done; }
phase() { local name=$1; shift
  echo "=== phase $name $(date -u +%T)"
  local end=$(( $(date +%s) + 30 ))
  for w in 1 2; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); P client /x/kec-amd64 exec $name$w$n > /dev/null 2>&1; sleep 3; done ) & done
  sleep 10; echo "$(date -u +%T) fault: $*"; eval "$@"; wait; waitready
  local t=$(date +%s) o=1
  while [ $(( $(date +%s) - t )) -lt 600 ]; do o=$(P client /x/kec-amd64 states 2>&1 | tail -1 | sed -n 's/.*, \([0-9]*\) not ended/\1/p'); [ "$o" = 0 ] && break; sleep 10; done
  P client /x/kec-amd64 states 2>&1 | tail -4
  echo "RESULT $name not-ended=$o after $(( $(date +%s) - t )) s, counter: $(P client /x/kec-amd64 counter)"
}
phase none true
phase kill1 'docker compose kill -s KILL kestra >/dev/null 2>&1; sleep 3; docker compose start kestra >/dev/null 2>&1'
phase kill2 'docker compose kill -s KILL kestra >/dev/null 2>&1; sleep 3; docker compose start kestra >/dev/null 2>&1'
phase kill3 'docker compose kill -s KILL kestra >/dev/null 2>&1; sleep 3; docker compose start kestra >/dev/null 2>&1'
phase term 'docker compose stop -t 60 kestra >/dev/null 2>&1; docker compose start kestra >/dev/null 2>&1'
phase pgpause 'docker compose pause postgres >/dev/null; sleep 25; docker compose unpause postgres >/dev/null'
phase pgrestart 'docker compose restart postgres >/dev/null 2>&1'
phase pgkill 'docker compose kill -s KILL postgres >/dev/null 2>&1; sleep 2; docker compose start postgres >/dev/null 2>&1'
docker compose logs -t kestra 2>&1 | grep -iE "Cannot release|running count|slot" | grep -v "is queued due" | cut -c1-400 | sort | uniq | tail -20
