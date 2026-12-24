#!/bin/bash
# crash-loses-jobs.sh: Faktory 1.10.0 in its documented Docker setup, without hydo. 20 jobs are
# pushed (each PUSH answered +OK), then the container is killed as a crash or an OOM kill ends it
# (docker kill), and started again. Then the same with docker stop. Needs Docker and python3.
set -u
docker rm -f fk-crash > /dev/null 2>&1; docker volume rm fk-crash-data > /dev/null 2>&1
docker run -d --name fk-crash -v fk-crash-data:/var/lib/faktory -e FAKTORY_PASSWORD=pass-for-a-test \
  -p 127.0.0.1:7419:7419 contribsys/faktory:1.10.0 /faktory -b :7419 -w :7420 -e production > /dev/null
fk() { # fk <command>...: one connection, HELLO with the password hash, then each command's answer
python3 - "$@" <<'PY'
import hashlib, json, socket, sys
s = socket.create_connection(("127.0.0.1", 7419)); f = s.makefile("rb")
hi = json.loads(f.readline()[4:]); h = hashlib.sha256(("pass-for-a-test" + hi["s"]).encode()).digest()
for _ in range(hi.get("i", 1) - 1): h = hashlib.sha256(h).digest()
def cmd(c):
    s.sendall((c + "\r\n").encode()); l = f.readline().decode().strip()
    if l.startswith("$") and l != "$-1": l = f.read(int(l[1:]) + 2).decode().strip()
    return l
cmd("HELLO " + json.dumps({"v": 2, "pwdhash": h.hex()}))
for c in sys.argv[1:]: print(cmd(c))
PY
}
size() { fk INFO | python3 -c 'import json,sys; print(json.load(sys.stdin)["faktory"]["queues"].get("default", 0))'; }
wait_up() { for _ in $(seq 1 30); do fk > /dev/null 2>&1 && return; sleep 1; done; }
wait_up
for n in $(seq 1 20); do echo "PUSH {\"jid\":\"crash-test-$n\",\"jobtype\":\"test\",\"args\":[$n]}"; done > /tmp/pushes
mapfile -t P < /tmp/pushes
echo "PUSH answers: $(fk "${P[@]}" | sort | uniq -c | tr -s ' ')"
echo "jobs in the queue before the crash: $(size)"
docker kill fk-crash > /dev/null; docker start fk-crash > /dev/null; wait_up
echo "jobs in the queue after docker kill and a start: $(size)"
mapfile -t P < <(sed 's/crash-test/stop-test/' /tmp/pushes)
fk "${P[@]}" > /dev/null
docker stop fk-crash > /dev/null; docker start fk-crash > /dev/null; wait_up
echo "jobs in the queue after 20 more pushes, docker stop and a start: $(size)"
docker rm -f fk-crash > /dev/null; docker volume rm fk-crash-data > /dev/null
