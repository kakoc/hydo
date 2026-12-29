#!/bin/bash
# OpnForm v2.10.0 on the runner's Docker, without hydo: public forms with a limit of 10
# submissions ("max_submissions_count"), then (1) 15 answers 2 s apart, (2) 15 answers one right
# after another, (3) a burst of 30 at once, (4) 15 answers while the queue worker is stopped, then
# the worker started again, (5) 8 answers while the worker is stopped, then Redis killed and started
# again, (6) 40 answers at once with the worker running, then Redis killed at once. Expected: at
# most 10 stored submissions per limited form, and every answer acknowledged "saved" is stored.
cd "$(dirname "$0")/.."
docker compose up -d 2>&1 | tail -2
A=http://localhost/api
t0=$(date +%s)
until [ "$(curl -s -o /dev/null -w '%{http_code}' $A/forms/none)" = 404 ]; do sleep 3; [ $(( $(date +%s) - t0 )) -gt 400 ] && { echo "not ready"; docker compose logs api | tail -40; exit 1; }; done
echo "ready after $(( $(date +%s) - t0 )) s"
reg=$(curl -s -X POST $A/register -H 'content-type: application/json' -H 'accept: application/json' -d '{"name":"Admin","email":"admin@hydo.dev","password":"Passw0rd-1","password_confirmation":"Passw0rd-1","hear_about_us":"other"}')
echo "register: ${reg:0:300}"
T=$(echo "$reg" | jq -r '.token // empty')
[ -z "$T" ] && { reg=$(curl -s -X POST $A/login -H 'content-type: application/json' -H 'accept: application/json' -d '{"email":"admin@hydo.dev","password":"Passw0rd-1"}'); echo "login: ${reg:0:300}"; T=$(echo "$reg" | jq -r '.token // empty'); }
H=(-H "authorization: Bearer $T" -H 'content-type: application/json' -H 'accept: application/json')
ws=$(curl -s "${H[@]}" $A/open/workspaces); echo "workspaces: ${ws:0:300}"
W=$(echo "$ws" | jq -r '.[0].id // .data[0].id // empty')
SQL() { docker compose exec -T db psql -U forge -d forge -At -c "$1"; }
FID=11111111-2222-4333-8444-555555555555
mkform() { # mkform <title> <limit>: prints the slug
  curl -s "${H[@]}" -X POST $A/open/forms -d "{\"workspace_id\":$W,\"title\":\"$1\",\"visibility\":\"public\",\"language\":\"en\",\"theme\":\"default\",\"presentation_style\":\"classic\",\"width\":\"centered\",\"size\":\"md\",\"border_radius\":\"small\",\"dark_mode\":\"light\",\"color\":\"#3B82F6\",\"uppercase_labels\":false,\"no_branding\":false,\"transparent_background\":false,\"max_submissions_count\":$2,\"properties\":[{\"id\":\"$FID\",\"name\":\"Name\",\"type\":\"text\",\"required\":false}]}" > /tmp/form.json
  jq -r '.form.slug // .data.slug // .slug // empty' /tmp/form.json
}
S1=$(mkform lim-serial 10); echo "form 1: $S1 $(head -c 400 /tmp/form.json)"
[ -z "$S1" ] && { echo "no form"; SQL '\d forms' | head -60; exit 1; }
answer() { curl -s -o /tmp/ans.$2.json -w '%{http_code}' -X POST $A/forms/$1/answer -H 'content-type: application/json' -H 'accept: application/json' -d "{\"$FID\":\"respondent $2\"}"; }
stored() { SQL "SELECT count(*) FROM form_submissions s JOIN forms f ON f.id = s.form_id WHERE f.slug = '$1';"; }
serial() { local s=$1 n=$2 tag=$3; local codes=""; for i in $(seq 1 $n); do codes="$codes $(answer $s $tag$i)"; done; echo "$codes"; }
c=""; for i in $(seq 1 15); do c="$c $(answer $S1 a$i)"; sleep 2; done; sleep 8
echo "RESULT serial, 2 s apart: answers [$c] stored $(stored $S1) (limit 10)"
head -c 300 /tmp/ans.a1.json; echo; head -c 300 /tmp/ans.a15.json; echo
S0=$(mkform lim-fast 10); c=$(serial $S0 15 f); sleep 8
echo "RESULT serial, at once one after another: answers [$c] stored $(stored $S0) (limit 10)"
S2=$(mkform lim-burst 10); mkdir -p /tmp/b; rm -f /tmp/b/*
for i in $(seq 1 30); do ( answer $S2 b$i > /tmp/b/$i ) & done; wait; sleep 10
echo "RESULT burst 30: answers $(cat /tmp/b/* | sort | uniq -c | tr '\n' ' ') stored $(stored $S2) (limit 10)"
S3=$(mkform lim-noworker 10); docker compose stop api-worker 2>&1 | tail -1
c=$(serial $S3 15 c); echo "while the worker is stopped: answers [$c] stored $(stored $S3)"
docker compose start api-worker 2>&1 | tail -1; sleep 25
echo "RESULT worker stopped: stored $(stored $S3) after the worker started (limit 10)"
S4=$(mkform redis-kill 50); docker compose stop api-worker 2>&1 | tail -1
c=$(serial $S4 8 d); echo "acked while queued: [$c] stored $(stored $S4)"
docker compose kill redis 2>&1 | tail -1; docker compose start redis 2>&1 | tail -1; sleep 5
docker compose start api-worker 2>&1 | tail -1; sleep 25
echo "RESULT redis kill, worker stopped: 8 answered, stored $(stored $S4)"
S5=$(mkform redis-kill-running 500); mkdir -p /tmp/k; rm -f /tmp/k/*
for i in $(seq 1 40); do ( answer $S5 k$i > /tmp/k/$i ) & done; wait; docker compose kill redis 2>&1 | tail -1
echo "answers before the kill: $(cat /tmp/k/* | sort | uniq -c | tr '\n' ' ') stored $(stored $S5)"
docker compose start redis 2>&1 | tail -1; sleep 30
echo "RESULT redis kill, worker running: 40 answered at once, stored $(stored $S5)"
docker compose exec -T redis redis-cli CONFIG GET appendonly; docker compose exec -T redis redis-cli CONFIG GET save
docker compose logs api api-worker 2>&1 | grep -iE 'error|exception' | cut -c1-250 | sort | uniq -c | sort -rn | head -10
