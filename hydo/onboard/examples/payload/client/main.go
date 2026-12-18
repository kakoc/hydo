// pyc is the test client of the Payload example: the workload's notes and logins through the REST
// API of a Payload app (the blank template with a collection notes), the read-back and the checks.
//
//	pyc ready               the app answers GET /api/users/me with 200
//	pyc init                the first user (POST /api/users/first-register) and its login
//	pyc op save             one note of the command: its create, one or two edits, and in one
//	                        command of four a delete
//	pyc op pair             a note of the command, then two clients at once each change one of
//	                        its fields (body and tag), then a read of both
//	pyc op login            a user of the command, then two clients at once log in as it, then
//	                        each asks GET /api/users/me with its token
//	pyc readback            the final: of the messages check: each note write's effect
//	pyc check pairs         both changes of each pair of the workload are in the note
//	pyc check logins        every acknowledged login's token named its user
//	pyc check serves        the app saves a new note and shows it
//
// The app listens on 10.89.0.11:3000; its database is MongoDB. The client logs in as the first
// user, whom init makes, and keeps the token in /data/pyc/token; a new login after a 401 or 403
// runs under a file lock, one at a time.
//
// Keys and values. A note is the register n<n> (n is the command that made it), named
// hydo-n<n>-<seed>. Its value is its field body, v<k>: k is the seq of the write that set it. The
// history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/notes (value v1)
//	edit    e  PATCH /api/notes/<id> with body only (value v<seq>)
//	delete  x  DELETE /api/notes/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The pairs and the logins have their own journals.
package main

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

const (
	base   = "http://10.89.0.11:3000"
	keyDir = "/data/pyc"
	email  = "hydo@example.com"
	pass   = "hydo-Payload-1" // the first user's password, set by init
	prog   = "pyc"
	// the prefix of the events of a reaction (A=py.save_acked+<ms>:cut)
	eventPrefix = "py"
)

func envDef(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

func atoiDef(s string, d int) int {
	if n, err := strconv.Atoi(strings.TrimSpace(s)); err == nil {
		return n
	}
	return d
}

func cmdID() int { return atoiDef(os.Getenv("HYDO_CMD_ID"), 0) }

// seed is the run's seed. init keeps it in /data/pyc/seed: the read-back, a final command, may run
// without HYDO_SEED.
func seed() uint64 {
	if b, err := os.ReadFile(filepath.Join(keyDir, "seed")); err == nil {
		return uint64(atoiDef(string(b), 0))
	}
	return uint64(atoiDef(os.Getenv("HYDO_SEED"), 0))
}

func rng() *rand.Rand { return rand.New(rand.NewPCG(seed(), uint64(cmdID()))) }

func appendLine(path, line string) {
	if path == "" {
		return
	}
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	f.WriteString(line + "\n")
	f.Close()
}

// appendSynced appends a line and syncs the file and its directory: the read-back after a power
// cut needs it.
func appendSynced(path, line string) {
	os.MkdirAll(filepath.Dir(path), 0o755)
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	f.WriteString(line + "\n")
	f.Sync()
	f.Close()
	if d, err := os.Open(filepath.Dir(path)); err == nil {
		syscall.Fsync(int(d.Fd()))
		d.Close()
	}
}

func readLines(path string) []string {
	b, err := os.ReadFile(path)
	if err != nil {
		return nil
	}
	var out []string
	for _, l := range strings.Split(string(b), "\n") {
		if l = strings.TrimSpace(l); l != "" {
			out = append(out, l)
		}
	}
	return out
}

func uptimeNs() string {
	b, err := os.ReadFile("/proc/uptime")
	if err != nil {
		return "-"
	}
	f := strings.Fields(string(b))
	if len(f) == 0 {
		return "-"
	}
	return strings.Replace(f[0], ".", "", 1) + "0000000"
}

func hrec(hist string, proc any, typ string, args ...string) {
	out := envDef("HYDO_HIST_OUT", "/dev/console")
	if out == "off" {
		return
	}
	f, err := os.OpenFile(out, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	f.WriteString(fmt.Sprintf("HYDO-HIST %s %v %s %s %s\n", hist, proc, typ, uptimeNs(), strings.Join(args, " ")))
}

// event writes an SDK assertion record to the console, the event of a reaction
// (A=py.save_acked+<ms>:cut, hydo explore --reactive-at py.save_acked@20).
func event(id string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintf(f, "HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}\n", id)
}

func enc(s string) string {
	var b strings.Builder
	for _, c := range []byte(s) {
		if c <= ' ' || strings.IndexByte("%@,[]:;=", c) >= 0 {
			fmt.Fprintf(&b, "%%%02X", c)
		} else {
			b.WriteByte(c)
		}
	}
	return b.String()
}

// ---- HTTP ----

type answer struct {
	status int
	body   []byte
	err    error
}

func (a answer) obj() map[string]any {
	var m map[string]any
	json.Unmarshal(a.body, &m)
	return m
}

func (a answer) text() string {
	t := strings.TrimSpace(string(a.body))
	if len(t) > 300 {
		t = t[:300]
	}
	return fmt.Sprintf("%d %s", a.status, t)
}

func do(method, path string, hdr map[string]string, body []byte, timeout time.Duration) answer {
	req, err := http.NewRequest(method, base+path, bytes.NewReader(body))
	if err != nil {
		return answer{err: err}
	}
	for k, v := range hdr {
		req.Header.Set(k, v)
	}
	c := &http.Client{Timeout: timeout, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	resp, err := c.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	if err != nil {
		return answer{status: resp.StatusCode, err: err}
	}
	return answer{status: resp.StatusCode, body: b}
}

func jsonBody(v any) []byte {
	b, _ := json.Marshal(v)
	return b
}

func str(m map[string]any, name string) string {
	if s, ok := m[name].(string); ok {
		return s
	}
	return ""
}

// ---- the writes and their outcomes ----

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("pex", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", o.id())
}

func finish(o op, oc, sysID, why string) {
	// the client's own journal, synced before the history record: a write answered just before
	// a power cut is then judged even when the carried $HYDO_OUTCOMES lacks its last line
	appendSynced(filepath.Join(keyDir, "outcomes"), o.id()+" "+oc)
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	item := o.id()
	if sysID != "" {
		item += ";o=" + enc(sysID)
	}
	hrec("w", cmdID(), t, "send", "w", item)
	if oc == "ack" {
		event(eventPrefix + ".write_acked")
		if o.kind == "p" {
			event(eventPrefix + ".save_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "%s: %s: %s: %s\n", prog, o.id(), oc, why)
	}
}

func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status >= 200 && a.status < 300:
		return "ack", ""
	case a.status >= 400 && a.status < 500 && a.status != 408 && a.status != 429:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

func opsByKey() (map[string][]op, map[string]string) {
	by := map[string][]op{}
	oc := map[string]string{}
	// the carried $HYDO_OUTCOMES, then the client's synced journal: the last line of an id wins,
	// and a certain outcome is never replaced by unknown
	lines := append(readLines(os.Getenv("HYDO_OUTCOMES")), readLines(filepath.Join(keyDir, "outcomes"))...)
	for _, l := range lines {
		f := strings.Fields(l)
		if len(f) != 2 {
			continue
		}
		o, ok := parseID(f[0])
		if !ok {
			continue
		}
		prev, seen := oc[f[0]]
		if !seen {
			by[o.key] = append(by[o.key], o)
		}
		if f[1] == "unknown" && seen && prev != "unknown" {
			continue
		}
		oc[f[0]] = f[1]
	}
	for k := range by {
		sort.SliceStable(by[k], func(i, j int) bool { return by[k][i].seq < by[k][j].seq })
	}
	return by, oc
}

// judge writes the read-back's status records of the history w. stored gives each key's final
// value ("x" when the system holds none) and how many objects hold it; more than one is a
// duplicate, which effects: at-most-one fails.
func judge(stored func(key string) (string, int)) {
	const proc = 100000
	by, oc := opsByKey()
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	say := func(f string, a ...any) {
		if odd++; odd <= 12 {
			fmt.Printf(f+"\n", a...)
		}
	}
	for _, k := range keys {
		ops := by[k]
		v, n := stored(k)
		if n > 1 {
			say("%s: %d objects hold it", k, n)
		}
		lastAck := -1
		for i, o := range ops {
			if oc[o.id()] == "ack" {
				lastAck = i
			}
		}
		cand := map[string]bool{}
		if lastAck >= 0 {
			cand[ops[lastAck].val] = true
		} else {
			cand["x"] = true
		}
		for i, o := range ops {
			if i > lastAck && oc[o.id()] == "unknown" {
				cand[o.val] = true
			}
		}
		for i, o := range ops {
			it := o.id()
			switch {
			case o.kind == "p" && n > 1:
				switch oc[o.id()] {
				case "ack":
					it += ";s=ok"
				case "failed":
					it += ";s=fail;e=refused"
				default:
					it += ";s=info"
				}
				it += fmt.Sprintf(";f=%d", n)
			case oc[o.id()] == "ack":
				it += ";s=ok"
				if i == lastAck {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the object is "+v)
					}
				}
			case oc[o.id()] == "failed":
				it += ";s=fail;e=refused"
				if lastAck < 0 && i == len(ops)-1 && o.kind == "p" {
					if v == "x" {
						it += ";f=0"
					} else {
						it += ";f=1"
					}
				}
			default:
				it += ";s=info"
			}
			ids, items = append(ids, o.id()), append(items, it)
		}
		if !cand[v] {
			var cs []string
			for x := range cand {
				cs = append(cs, x)
			}
			sort.Strings(cs)
			say("%s is %s, which no acknowledged or unknown write left (expected %s)", k, v, strings.Join(cs, " or "))
		}
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
}




func token() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "token"))
	return strings.TrimSpace(string(b))
}

func keepToken(t string) {
	appendSynced(filepath.Join(keyDir, "token.new"), t)
	os.Rename(filepath.Join(keyDir, "token.new"), filepath.Join(keyDir, "token"))
}

// loginAs logs a user in and returns the token.
func loginAs(user, password string) (string, answer) {
	a := do("POST", "/api/users/login", map[string]string{"Content-Type": "application/json"},
		jsonBody(map[string]any{"email": user, "password": password}), 60*time.Second)
	return str(a.obj(), "token"), a
}

// relogin makes a new token for the first user, one process at a time (flock), unless another
// process made one since `old` was read.
func relogin(old string) bool {
	f, err := os.OpenFile(filepath.Join(keyDir, "login.lock"), os.O_CREATE|os.O_RDWR, 0o644)
	if err != nil {
		return false
	}
	defer f.Close()
	syscall.Flock(int(f.Fd()), syscall.LOCK_EX)
	defer syscall.Flock(int(f.Fd()), syscall.LOCK_UN)
	if t := token(); t != "" && t != old {
		return true
	}
	t, a := loginAs(email, pass)
	if a.err != nil || a.status != 200 || t == "" {
		fmt.Fprintln(os.Stderr, "pyc: login:", a.err, a.text())
		return false
	}
	keepToken(t)
	return true
}

// call sends one request with the first user's token; on 401 or 403 it logs in again and sends
// it once more (a request that got 401 or 403 did nothing).
func call(method, path string, body any, timeout time.Duration) answer {
	var b []byte
	if body != nil {
		b = jsonBody(body)
	}
	t := token()
	send := func(t string) answer {
		h := map[string]string{"Authorization": "JWT " + t}
		if body != nil {
			h["Content-Type"] = "application/json"
		}
		return do(method, path, h, b, timeout)
	}
	a := send(t)
	if a.err == nil && (a.status == 401 || a.status == 403) && relogin(t) {
		a = send(token())
	}
	return a
}

func name(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

// doc returns the "doc" object of an answer (create and update), or the answer itself (a read).
func doc(a answer) map[string]any {
	m := a.obj()
	if d, ok := m["doc"].(map[string]any); ok {
		return d
	}
	return m
}

// noteIDs: key -> the id that the create's answer named, from the client's journal.
func noteIDs() map[string]string {
	out := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = f[1]
		}
	}
	return out
}

// ---- init ----

func ready() int {
	a := do("GET", "/api/users/me", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("pyc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	if t, a := loginAs(email, pass); a.status == 200 && t != "" {
		keepToken(t)
	} else {
		a := do("POST", "/api/users/first-register", map[string]string{"Content-Type": "application/json"},
			jsonBody(map[string]any{"email": email, "password": pass}), 120*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("pyc: init: the first user:", a.err, a.text())
			return 1
		}
		t, l := loginAs(email, pass)
		if l.err != nil || l.status != 200 || t == "" {
			fmt.Println("pyc: init: login:", l.err, l.text())
			return 1
		}
		keepToken(t)
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("pyc: init: the first user", email)
	return 0
}

// ---- the workload ----

// serial: with the file /etc/pyc-serial (the contrast's root), the two clients of a pair or a
// login run one after the other instead of at once.
func serial() bool {
	_, err := os.Stat("/etc/pyc-serial")
	return err == nil
}

// opSave: the command's note. The create, then one or two edits of its body, and in one command
// of four a delete. A write whose outcome is not certain ends the command.
func opSave() int {
	r := rng()
	key := "n" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/api/notes", map[string]any{"name": name(key), "body": "v1"}, 60*time.Second)
	oc, why := outcome(a)
	id := str(doc(a), "id")
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), key+" "+id)
	}
	finish(o, oc, id, why)
	if oc != "ack" || id == "" {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := call("PATCH", "/api/notes/"+id, map[string]any{"body": o.val}, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", "/api/notes/"+id, nil, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
	}
	return 0
}

// opPair: the command's note q<n> with body b0 and tag t0; then two clients at once, one sets
// body b1, the other tag t1 (PATCH with that field only); then a read. Each PATCH changes only
// its field, so after both are acknowledged the note must hold b1 and t1. The journal pairs keeps
// "<key> <id> <outcome of body> <outcome of tag> <body read> <tag read>".
func opPair() int {
	key := "q" + strconv.Itoa(cmdID())
	a := call("POST", "/api/notes", map[string]any{"name": name(key), "body": "b0", "tag": "t0"}, 60*time.Second)
	id := str(doc(a), "id")
	if a.err != nil || a.status != 201 && a.status != 200 || id == "" {
		fmt.Fprintln(os.Stderr, "pyc: pair: create:", a.err, a.text())
		return 0
	}
	var wg sync.WaitGroup
	oc := make([]string, 2)
	for j, f := range []map[string]any{{"body": "b1"}, {"tag": "t1"}} {
		wg.Add(1)
		go func(j int, f map[string]any) {
			defer wg.Done()
			hrec("q", cmdID()*2+j, "invoke", "pair", "q", fmt.Sprintf("%s.%d", key, j))
			r := call("PATCH", "/api/notes/"+id, f, 60*time.Second)
			oc[j], _ = outcome(r)
			hrec("q", cmdID()*2+j, map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc[j]], "pair", "q", fmt.Sprintf("%s.%d", key, j))
			if oc[j] != "ack" {
				fmt.Fprintf(os.Stderr, "pyc: pair %s field %d: %s: %s\n", key, j, oc[j], r.text())
			}
		}(j, f)
		if serial() {
			wg.Wait()
		}
	}
	wg.Wait()
	g := call("GET", "/api/notes/"+id+"?depth=0", nil, 60*time.Second)
	body, tag := "-", "-"
	if g.err == nil && g.status == 200 {
		body, tag = str(g.obj(), "body"), str(g.obj(), "tag")
	}
	appendSynced(filepath.Join(keyDir, "pairs"), fmt.Sprintf("%s %s %s %s %s %s", key, id, oc[0], oc[1], body, tag))
	if oc[0] == "ack" && oc[1] == "ack" {
		event(eventPrefix + ".pair_acked")
	}
	return 0
}

// opLogin: the command's user u<n>; then two clients at once log in as it; then each asks
// GET /api/users/me with its own token. A login that answered 200 must give a token that names
// the user. The journal logins keeps "<id> <outcome> <user> <me: ok|lost|-> <token>".
func opLogin() int {
	u := fmt.Sprintf("u%d-%d@example.com", cmdID(), seed())
	pw := "hydo-user-" + strconv.Itoa(cmdID())
	a := call("POST", "/api/users", map[string]any{"email": u, "password": pw}, 60*time.Second)
	if a.err != nil || a.status != 201 && a.status != 200 {
		fmt.Fprintln(os.Stderr, "pyc: login: create the user:", a.err, a.text())
		return 0
	}
	var wg sync.WaitGroup
	for j := 0; j < 2; j++ {
		wg.Add(1)
		go func(j int) {
			defer wg.Done()
			id := fmt.Sprintf("login.%d.%d", cmdID(), j)
			hrec("s", cmdID()*2+j, "invoke", "login", "s", id)
			t, l := loginAs(u, pw)
			oc, why := outcome(l)
			if oc == "ack" && t == "" {
				oc, why = "unknown", "no token: "+l.text()
			}
			me := "-"
			if oc == "ack" {
				time.Sleep(300 * time.Millisecond)
				m := do("GET", "/api/users/me", map[string]string{"Authorization": "JWT " + t}, nil, 60*time.Second)
				usr, _ := m.obj()["user"].(map[string]any)
				switch {
				case m.err == nil && m.status == 200 && str(usr, "email") == u:
					me = "ok"
				case m.err == nil && m.status == 200 && usr == nil && tokenExp(t) > 0 && time.Now().Unix() >= tokenExp(t):
					me = "expired" // a clock step passed the token's expiry
				case m.err == nil && m.status == 200 && usr == nil:
					me = "lost"
				default:
					me = "?" // no certain answer
				}
			}
			if t == "" {
				t = "-"
			}
			appendSynced(filepath.Join(keyDir, "logins"), fmt.Sprintf("%s %s %s %s %s", id, oc, u, me, t))
			hrec("s", cmdID()*2+j, map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "login", "s", id)
			if oc == "ack" {
				event(eventPrefix + ".login_acked")
			} else {
				fmt.Fprintf(os.Stderr, "pyc: %s: %s: %s\n", id, oc, why)
			}
		}(j)
		if serial() {
			wg.Wait()
		}
	}
	wg.Wait()
	return 0
}

// tokenExp is the expiry (exp, Unix seconds) that a JSON web token names, or 0.
func tokenExp(t string) int64 {
	p := strings.Split(t, ".")
	if len(p) != 3 {
		return 0
	}
	b, err := base64.RawURLEncoding.DecodeString(p[1])
	if err != nil {
		return 0
	}
	var c struct {
		Exp float64 `json:"exp"`
	}
	json.Unmarshal(b, &c)
	return int64(c.Exp)
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := call("GET", "/api/notes?limit=1&depth=0", nil, 20*time.Second)
			if a.err == nil && a.status == 200 {
				return true
			}
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// allNotes lists every note, 500 a page.
func allNotes() ([]map[string]any, error) {
	var out []map[string]any
	for page := 1; page < 100; page++ {
		a := call("GET", fmt.Sprintf("/api/notes?limit=500&page=%d&depth=0&sort=createdAt", page), nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, fmt.Errorf("GET /api/notes: %v %s", a.err, a.text())
		}
		var r struct {
			Docs        []map[string]any `json:"docs"`
			HasNextPage bool             `json:"hasNextPage"`
		}
		if err := json.Unmarshal(a.body, &r); err != nil {
			return nil, err
		}
		out = append(out, r.Docs...)
		if !r.HasNextPage {
			break
		}
	}
	return out, nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: the app did not answer within 300 s of the heal")
		return 0
	}
	notes, err := allNotes()
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	count := map[string]int{}
	val := map[string]string{}
	suffix := fmt.Sprintf("-%d", seed())
	for _, n := range notes {
		nm := str(n, "name")
		if !strings.HasPrefix(nm, "hydo-n") || !strings.HasSuffix(nm, suffix) {
			continue
		}
		k := strings.TrimSuffix(strings.TrimPrefix(nm, "hydo-"), suffix)
		count[k]++
		val[k] = str(n, "body")
	}
	judge(func(k string) (string, int) {
		if count[k] == 0 {
			return "x", 0
		}
		return val[k], count[k]
	})
	return 0
}

// ---- the checks ----

// checkPairs: for each pair whose two changes were both acknowledged, the note holds both, at the
// command's own read and at the end.
func checkPairs() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("pyc: check pairs: the app did not answer within 300 s of the heal")
		return 1
	}
	bad, n := 0, 0
	for _, l := range readLines(filepath.Join(keyDir, "pairs")) {
		f := strings.Fields(l)
		if len(f) != 6 || f[2] != "ack" || f[3] != "ack" {
			continue
		}
		n++
		if f[4] != "-" && (f[4] != "b1" || f[5] != "t1") {
			bad++
			fmt.Printf("pyc: check pairs: %s: both changes acknowledged, but the read after them gave body %s, tag %s\n", f[0], f[4], f[5])
		}
		g := call("GET", "/api/notes/"+f[1]+"?depth=0", nil, 60*time.Second)
		if g.err != nil || g.status != 200 {
			fmt.Println("pyc: check pairs: GET", f[0], g.err, g.text())
			return 1
		}
		if b, t := str(g.obj(), "body"), str(g.obj(), "tag"); b != "b1" || t != "t1" {
			bad++
			fmt.Printf("pyc: check pairs: %s: both changes acknowledged, but at the end it holds body %s, tag %s\n", f[0], b, t)
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("pyc: check pairs: %d pairs with both changes acknowledged hold both\n", n)
	return 0
}

// checkLogins: every acknowledged login's token named its user right after the login (the
// command's GET /api/users/me). A later check would mix in the tokens' expiry (two hours) under
// clock steps, so the command's own read is the evidence.
func checkLogins() int {
	bad, n := 0, 0
	for _, l := range readLines(filepath.Join(keyDir, "logins")) {
		f := strings.Fields(l)
		if len(f) != 5 || f[1] != "ack" {
			continue
		}
		n++
		if f[3] == "lost" {
			bad++
			fmt.Printf("pyc: check logins: %s: the login of %s answered 200, but GET /api/users/me with its token right after named no user\n", f[0], f[2])
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("pyc: check logins: %d acknowledged logins named their user\n", n)
	return 0
}

func checkServes() int {
	a := call("POST", "/api/notes", map[string]any{"name": fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()), "body": "s"}, 60*time.Second)
	id := str(doc(a), "id")
	if a.err != nil || a.status != 201 && a.status != 200 || id == "" {
		fmt.Println("pyc: check serves: create:", a.err, a.text())
		return 1
	}
	if g := call("GET", "/api/notes/"+id, nil, 60*time.Second); g.err != nil || g.status != 200 {
		fmt.Println("pyc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/notes/"+id, nil, 30*time.Second)
	return 0
}

func main() {
	arg := func(i int) string {
		if len(os.Args) > i {
			return os.Args[i]
		}
		return ""
	}
	var rc int
	switch arg(1) + " " + arg(2) {
	case "ready ":
		rc = ready()
	case "init ":
		rc = initAll()
	case "op save":
		rc = opSave()
	case "op pair":
		rc = opPair()
	case "op login":
		rc = opLogin()
	case "readback ":
		rc = readBack()
	case "check pairs":
		rc = checkPairs()
	case "check logins":
		rc = checkLogins()
	case "check serves":
		rc = checkServes()
	default:
		fmt.Fprintln(os.Stderr, "usage: pyc ready|init|op save|op pair|op login|readback|check pairs|check logins|check serves")
		rc = 2
	}
	os.Exit(rc)
}
