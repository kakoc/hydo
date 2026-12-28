#!/bin/bash
# Inngest self-hosted on the runner's Docker, without hydo: event requests from 4 clients while
# Inngest is killed and stopped, Redis is paused and PostgreSQL restarts, then the final check.
cd "$(dirname "$0")/.."
cat > docker-compose.override.yml <<'YML'
services:
  client:
    image: alpine:3.20
    command: sleep infinity
    volumes:
      - ./bin:/x
      - fx:/data/vol/fx
YML
docker compose up -d 2>&1 | tail -3
P() { docker compose exec -T -e IGC_DIR=/tmp/igc "$@"; }
t0=$(date +%s); until P client /x/igc-amd64 ready >/dev/null 2>&1; do sleep 3; [ $(( $(date +%s) - t0 )) -gt 300 ] && { echo "not ready"; docker compose logs inngest | tail -40; exit 1; }; done
P client /x/igc-amd64 sync 2>&1 | tail -2; echo "synced after $(( $(date +%s) - t0 )) s"
loops() { local end=$(( $(date +%s) + $2 ))
  for w in 1 2 3 4; do ( n=0; while [ $(date +%s) -lt $end ]; do n=$((n+1)); { date -u +%T.%3N; P client /x/igc-amd64 send $w$n$1; date -u +%T.%3N; } > /tmp/i-$w$n$1.out 2>&1; sleep 0.2; done ) & done; }
loops 0 170 &
for round in 1 2 3; do
  sleep 15; echo "$(date -u +%T) kill inngest"; docker compose kill -s KILL inngest >/dev/null 2>&1; sleep 3; docker compose start inngest >/dev/null 2>&1
done
sleep 15; echo "$(date -u +%T) stop inngest (SIGTERM)"; docker compose stop -t 30 inngest >/dev/null 2>&1; docker compose start inngest >/dev/null 2>&1
sleep 15; echo "$(date -u +%T) pause redis 15 s"; docker compose pause redis >/dev/null; sleep 15; docker compose unpause redis >/dev/null
sleep 15; echo "$(date -u +%T) restart postgres"; docker compose restart postgres >/dev/null 2>&1
sleep 15; echo "$(date -u +%T) kill app"; docker compose kill -s KILL app >/dev/null 2>&1; sleep 2; docker compose start app >/dev/null 2>&1
wait; sleep 5
grep -hv "^[0-9][0-9]:" /tmp/i-*.out | cut -c1-140 | sed 's/send [0-9]* /send N /' | sort | uniq -c | sort -rn | head -8
P client /x/igc-amd64 check 2>&1 | tail -14
docker compose ps
docker compose logs -t inngest 2>&1 | grep -iE "error|panic|fatal" | cut -c1-260 | sort | uniq -c | sort -rn | head -20
