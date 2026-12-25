#!/bin/bash
# The Kimai probe on a plain Docker host (no hydo): the documented Compose setup, an API token for
# the admin (inserted into kimai2_access_token), one customer, project and activity, then rounds of
# timer starts for the same user: 8 at once, and as a contrast 8 one after the other. Kimai's
# default timesheet.active_entries.hard_limit is 1: after each round at most 1 timer may run.
set -u
cd "$(dirname "$0")/.."
docker compose up -d 2>&1 | tail -2
T=hydo-probe-token-0123456789abcdef0123456789
U=http://localhost:8001
for i in $(seq 1 120); do curl -sf -o /dev/null "$U/api/ping" -H "Authorization: Bearer x" ; c=$(curl -s -o /dev/null -w '%{http_code}' "$U/en/login"); [ "$c" = 200 ] && break; sleep 3; done
echo "login page: $c after ~$((i*3)) s"
for i in $(seq 1 30); do docker compose exec -T sqldb mysql -ukimaiuser -pkimaipassword kimai -e "INSERT INTO kimai2_access_token (user_id, token, name) VALUES (1, '$T', 'probe')" 2>&1 | grep -v Warning && sleep 2 || break; done
docker compose exec -T sqldb mysql -ukimaiuser -pkimaipassword kimai -e "SELECT id, username FROM kimai2_users; SELECT id, user_id, name FROM kimai2_access_token; SELECT @@transaction_isolation" 2>&1 | grep -v Warning
A=(-H "Authorization: Bearer $T" -H 'Content-Type: application/json')
echo "== me"; curl -s "${A[@]}" $U/api/users/me | head -c 300; echo
echo "== config"; curl -s "${A[@]}" $U/api/config/timesheet | head -c 300; echo
c=$(curl -s "${A[@]}" -X POST $U/api/customers -d '{"name":"c1","country":"DE","currency":"EUR","timezone":"UTC","visible":true,"billable":true}'); echo "customer: ${c:0:200}"
cid=$(echo "$c" | python3 -c 'import sys,json;print(json.load(sys.stdin)["id"])')
p=$(curl -s "${A[@]}" -X POST $U/api/projects -d "{\"name\":\"p1\",\"customer\":$cid,\"visible\":true,\"billable\":true}"); echo "project: ${p:0:200}"
pid=$(echo "$p" | python3 -c 'import sys,json;print(json.load(sys.stdin)["id"])')
a=$(curl -s "${A[@]}" -X POST $U/api/activities -d "{\"name\":\"a1\",\"project\":$pid,\"visible\":true,\"billable\":true}"); echo "activity: ${a:0:200}"
aid=$(echo "$a" | python3 -c 'import sys,json;print(json.load(sys.stdin)["id"])')
start() { curl -s -o /dev/null -w '%{http_code} ' "${A[@]}" -X POST $U/api/timesheets -d "{\"begin\":\"$(date -u +%Y-%m-%dT%H:%M:%S)\",\"project\":$pid,\"activity\":$aid}"; }
active() { curl -s "${A[@]}" $U/api/timesheets/active | python3 -c 'import sys,json; d=json.load(sys.stdin); print(len(d), [x["id"] for x in d])'; }
stopall() { for id in $(curl -s "${A[@]}" $U/api/timesheets/active | python3 -c 'import sys,json; print(" ".join(str(x["id"]) for x in json.load(sys.stdin)))'); do curl -s -o /dev/null "${A[@]}" -X PATCH $U/api/timesheets/$id/stop; done; }
for r in 1 2 3 4 5; do
  stopall; start >/dev/null; sleep 1
  echo -n "round $r, 8 starts at once: answers "; for k in $(seq 1 8); do start & done; wait; echo; echo -n "  running timers now: "; active
done
for r in 1 2; do
  stopall; echo -n "contrast $r, 8 starts one after the other: answers "; for k in $(seq 1 8); do start; done; echo; echo -n "  running timers now: "; active
done
docker compose logs kimai 2>&1 | grep -i -E 'error|critical|deadlock' | cut -c1-300 | tail -15
docker compose down -v 2>&1 | tail -1
