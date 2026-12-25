#!/bin/bash
# A plain reproduction with curl against the documented Docker setup: an order request that takes
# longer than gunicorn's default 30 s timeout (here it waits for a quota row that another
# transaction holds) leaves its X-Idempotency-Key locked, and every retry answers 409.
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
P() { docker compose exec -T -e PXC_DIR=/tmp/pxc "$@"; }
for i in $(seq 1 90); do P client /x/pxc-amd64 ready >/dev/null 2>&1 && break; sleep 3; done
P -e PXC_EVENT=e1 -e PXC_QUOTA=100 client /x/pxc-amd64 init > /dev/null 2>&1
TOKEN=hydopretixtoken0123456789abcdefghijklmnopqrstuvwxyz0123456789ab
URL=http://localhost:8345/api/v1/organizers/hydo/events/e1
ITEM=$(curl -s -H "Authorization: Token $TOKEN" $URL/items/ | python3 -c 'import json,sys; print(json.load(sys.stdin)["results"][0]["id"])')
QUOTA=$(curl -s -H "Authorization: Token $TOKEN" $URL/quotas/ | python3 -c 'import json,sys; print(json.load(sys.stdin)["results"][0]["id"])')
BODY="{\"email\":\"buyer@example.com\",\"locale\":\"en\",\"payment_provider\":\"free\",\"positions\":[{\"item\":$ITEM}]}"
order() { curl -s -o /tmp/o.txt -w '%{http_code}' --max-time 70 -X POST -H "Authorization: Token $TOKEN" -H 'Content-Type: application/json' -H 'X-Idempotency-Key: demo-1' -d "$BODY" $URL/orders/; echo " $(head -c 200 /tmp/o.txt)"; }
echo "== 1. another transaction holds a lock on the order table for 45 s (a slow request: the order waits past gunicorn's 30 s)"
docker compose exec -T postgres psql -U pretix -d pretix -c "BEGIN; LOCK TABLE pretixbase_order IN SHARE ROW EXCLUSIVE MODE; SELECT pg_sleep(45); COMMIT;" > /dev/null &
sleep 2
echo "== 2. POST an order with X-Idempotency-Key: demo-1 ($(date -u +%T))"
echo "answer: $(order) ($(date -u +%T))"
docker compose logs pretix 2>&1 | grep -E "WORKER TIMEOUT|was sent SIG" | tail -2
wait
for t in 0 60 120; do
  sleep $t
  echo "== retry with the same key, $t s later ($(date -u +%T)): $(order)"
done
echo "== orders of buyer@example.com: $(curl -s -H "Authorization: Token $TOKEN" "$URL/orders/?email=buyer@example.com" | python3 -c 'import json,sys; print(json.load(sys.stdin)["count"])')"
echo "== the stored key:"
docker compose exec -T postgres psql -U pretix -d pretix -c "SELECT idempotency_key, request_path, response_code, created, locked FROM pretixapi_apicall"
