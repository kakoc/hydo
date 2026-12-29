#!/bin/bash
# Indico 3.3.15 on the runner's Docker, without hydo: a meeting with a registration form open to
# anyone and a limit of 10 registrations, then (1) 14 registrations one after another, (2) a burst
# of 30 at once on a second form. Expected: at most 10 registrations per form.
cd "$(dirname "$0")/.."
docker compose up -d 2>&1 | tail -2
A=http://localhost:9090
t0=$(date +%s)
until curl -s -o /dev/null -w '%{http_code}' -H 'Host: indico:59999' $A/ | grep -qE '^(200|301|302)$'; do sleep 5; [ $(( $(date +%s) - t0 )) -gt 600 ] && { echo "not ready"; docker compose logs indico | tail -40; exit 1; }; done
echo "ready after $(( $(date +%s) - t0 )) s"
docker compose cp native/setup.py indico:/opt/indico/tmp/setup.py
mk() { docker compose exec -T indico bash -c "cd /opt/indico && /opt/indico/.venv/bin/python /opt/indico/tmp/setup.py $1" 2>&1 | tail -3; }
F1=$(mk 10); echo "form 1: $F1"
E1=$(echo "$F1" | tail -1 | jq -r .event); R1=$(echo "$F1" | tail -1 | jq -r .regform)
reg() { # reg <event> <regform> <tag>: GET the form (session cookie, CSRF token), then POST
  local j=/tmp/ij.$3 u=$A/event/$1/registrations/$2/
  curl -s -c $j -b $j -H 'Host: indico:59999' $u > /tmp/ip.$3.html
  local t=$(grep -o 'name="csrf-token"[^>]*content="[^"]*"\|id="csrf-token"[^>]*content="[^"]*"' /tmp/ip.$3.html | grep -o 'content="[^"]*"' | head -1 | cut -d'"' -f2)
  curl -s -c $j -b $j -o /tmp/ir.$3.json -w '%{http_code}' -X POST -H 'Host: indico:59999' -H "X-CSRF-Token: $t" -H 'content-type: application/json' \
    -d "{\"email\":\"$3@example.com\",\"first_name\":\"Guest\",\"last_name\":\"$3\",\"affiliation\":\"\"}" $u
}
count() { docker compose exec -T postgres psql -U indico -d indico -At -c "SELECT count(*) FROM event_registration.registrations WHERE registration_form_id = $1 AND NOT is_deleted;"; }
c=""; for i in $(seq 1 14); do c="$c $(reg $E1 $R1 s$i)"; done
echo "RESULT serial: answers [$c] registrations $(count $R1) (limit 10)"
grep -o 'csrf[^>]*' /tmp/ip.s1.html | head -3; head -c 400 /tmp/ir.s1.json; echo; head -c 300 /tmp/ir.s14.json; echo
for round in 1 2; do
  F=$(mk 10); E=$(echo "$F" | tail -1 | jq -r .event); R=$(echo "$F" | tail -1 | jq -r .regform)
  mkdir -p /tmp/ib; rm -f /tmp/ib/*
  for i in $(seq 1 30); do ( reg $E $R b$round-$i > /tmp/ib/$i ) & done; wait
  echo "RESULT burst $round: answers $(cat /tmp/ib/* | sort | uniq -c | tr '\n' ' ') registrations $(count $R) (limit 10)"
done
docker compose logs indico 2>&1 | grep -iE 'error|exception|traceback' | cut -c1-200 | sort | uniq -c | sort -rn | head -8
