#!/bin/bash
# OpnForm v2.10.0 on the runner's Docker, without hydo: 40 answers at once, acknowledged "Form
# submission saved." with the queue worker running, then PostgreSQL killed at once and started
# again 10 s later. Then the worker's state, 10 more answers, and the worker started by hand.
# Expected: every acknowledged answer is stored.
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
answer() { curl -s -o /tmp/ans.$2.json -w '%{http_code}' -X POST $A/forms/$1/answer -H 'content-type: application/json' -H 'accept: application/json' -d "{\"$FID\":\"respondent $2\"}"; }
stored() { SQL "SELECT count(*) FROM form_submissions s JOIN forms f ON f.id = s.form_id WHERE f.slug = '$1';"; }
serial() { local s=$1 n=$2 tag=$3; local codes=""; for i in $(seq 1 $n); do codes="$codes $(answer $s $tag$i)"; done; echo "$codes"; }
S=$(mkform db-kill 500); mkdir -p /tmp/d; rm -f /tmp/d/*
for i in $(seq 1 40); do ( answer $S k$i > /tmp/d/$i ) & done; wait
docker compose kill db 2>&1 | tail -1; sleep 10; docker compose start db 2>&1 | tail -1
echo "answers: $(cat /tmp/d/* | sort | uniq -c | tr '\n' ' ')"
sleep 40
echo "RESULT db killed right after 40 answers: stored $(stored $S) of 40, failed_jobs $(SQL 'SELECT count(*) FROM failed_jobs;')"
echo "worker: $(docker compose ps -a --format '{{.Service}} {{.State}} {{.Status}}' api-worker)"
docker compose logs api-worker 2>&1 | grep -E 'StoreFormSubmissionJob|Worker|stopp|exit' | grep -v '#' | cut -c1-160 | tail -8
c=$(serial $S 10 later); sleep 30
echo "RESULT 10 more answers [$c] 30 s later: stored $(stored $S) of 50"
docker compose start api-worker 2>&1 | tail -1; sleep 40
echo "RESULT after starting the worker by hand: stored $(stored $S) of 50"
docker compose exec -T redis redis-cli LLEN queues:default
