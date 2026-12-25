#!/bin/bash
# The Svix probe on a plain Docker host (no hydo): the documented Compose setup, one app and
# endpoint, then a message created while Redis is stopped (and while it is paused), retried with
# the same idempotency key and eventId once Redis is back. Prints what the API answered and what
# the receiver got.
set -u
cd "$(dirname "$0")/.."
export SVC_API=http://localhost:8071
docker compose up -d 2>&1 | tail -3
for i in $(seq 1 90); do curl -sf localhost:8071/api/v1/health/ >/dev/null && break; sleep 2; done
curl -s localhost:8071/api/v1/health/; echo
T=$(./bin/svc-amd64 token)
H=(-H "Authorization: Bearer $T" -H 'Content-Type: application/json')
post() { # post <path> <json> [idempotency key]: prints the status and the body
  local k=()
  [ -n "${3:-}" ] && k=(-H "idempotency-key: $3")
  curl -s -m 40 -o /tmp/body -w '%{http_code}' "${H[@]}" "${k[@]}" -X POST "localhost:8071$1" -d "$2"
  echo " $(head -c 300 /tmp/body)"
}
get() { curl -s -m 20 "${H[@]}" "localhost:8071$1" | head -c 600; echo; }
deliv() { docker compose exec -T receiver cat /rcv/deliveries 2>/dev/null; }
msg() { echo "{\"eventType\":\"hydo.event\",\"eventId\":\"$1\",\"payload\":{\"id\":\"$1\"}}"; }
echo "== app";      post /api/v1/app/ '{"name":"hydo","uid":"hydo"}'
echo "== endpoint"; post /api/v1/app/hydo/endpoint/ '{"url":"http://receiver:8000/hook","uid":"rcv","description":"probe"}'
echo "== a1 (no fault)"; post /api/v1/app/hydo/msg/ "$(msg a1)" k-a1
sleep 5; echo "-- deliveries:"; deliv

echo "== A: Redis stopped, create a2"
docker compose stop redis 2>&1 | tail -1
t0=$(date +%s.%N); post /api/v1/app/hydo/msg/ "$(msg a2)" k-a2; echo "took $(echo "$(date +%s.%N) $t0" | awk '{print $1-$2}') s"
docker compose start redis 2>&1 | tail -1; sleep 3
echo "-- retry a2, same key and eventId"; post /api/v1/app/hydo/msg/ "$(msg a2)" k-a2
echo "-- retry a2, a new key, same eventId"; post /api/v1/app/hydo/msg/ "$(msg a2)" k-a2b

echo "== B: Redis paused, create a3"
docker compose pause redis 2>&1 | tail -1
t0=$(date +%s.%N); post /api/v1/app/hydo/msg/ "$(msg a3)" k-a3; echo "took $(echo "$(date +%s.%N) $t0" | awk '{print $1-$2}') s"
docker compose unpause redis 2>&1 | tail -1; sleep 3
echo "-- retry a3, same key and eventId"; post /api/v1/app/hydo/msg/ "$(msg a3)" k-a3

echo "== a4 after the faults"; post /api/v1/app/hydo/msg/ "$(msg a4)" k-a4
sleep 40
echo "-- deliveries after 40 s:"; deliv
for id in a1 a2 a3 a4; do
  echo "-- GET msg $id"; get /api/v1/app/hydo/msg/$id/
  mid=$(curl -s "${H[@]}" localhost:8071/api/v1/app/hydo/msg/$id/ | sed -n 's/.*"id":"\(msg_[^"]*\)".*/\1/p')
  [ -n "$mid" ] && { echo "-- attempts of $mid"; get /api/v1/app/hydo/attempt/msg/$mid/; }
done
echo "== backend log (errors)"; docker compose logs backend 2>&1 | grep -i -E 'error|warn' | cut -c1-400 | tail -30
docker compose down -v 2>&1 | tail -1
