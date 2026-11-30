// csc is the test client of the Consul example: the cluster's setup, the workload's writes, the
// reads during the run, the sessions and locks, the read-back and the final checks. It speaks
// Consul's HTTP API with net/http and sends each request once, without retries.
//
//	csc ready <addr>      the agent at <addr> answers /v1/status/leader (a readiness check)
//	csc init              wait until every server knows the leader and the three voters
//	csc op <kind>         one write of the history w; the composer's HYDO_* variables drive it
//	csc read              a consistent read of a key whose last write was acknowledged
//	csc lock              a session with a TTL that takes a lock, and maybe gives it back
//	csc readback          the final: of the messages check: each key read at ?consistent
//	csc check <rule>      one check: reads, converge, sessions, serves
//	csc raw <node> <method> <path> [<body>]   one request (for a look by hand)
//
// The servers are c1, c2 and c3 (10.89.0.11 to .13), with the HTTP API on port 8500. A request
// goes to a server that the seed picks; a follower forwards a write to the leader.
//
// A key k<n> of the KV store is a register: its value is the tag w<cmd> of the write that last
// set it, or "-" when it does not exist. One command at a time writes a key (a lock file), and a
// key whose write had an unknown outcome is never written again, so the last acknowledged write,
// or an unknown write after it, decides the key's final value.
//
// The history w (a messages check): writes, one id each: <letter>.<key>.<seq>.<value>.
//
//	put     p  PUT /v1/kv/<key> of a new or an existing key
//	cas     c  PUT /v1/kv/<key>?cas=<index>, the index from a consistent read of the key
//	delete  d  DELETE /v1/kv/<key>
//	txn     t  PUT /v1/txn with 2 or 3 sets of new keys: one send per key, each with t
//	cdel    x  DELETE /v1/kv/<key>?cas=<index>
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): an answer 200 with the body
// true (a transaction: 200) acknowledges. A check-and-set's false, a transaction's 409, and a
// 500 "No cluster leader" (the server had no leader to forward to) fail. Every other answer, a
// timeout and no answer are unknown, because the leader may still commit the write.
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
	"time"
)

const (
	port     = "8500"
	stateDir = "/tmp/csc"
)

var nodes = []string{"c1", "c2", "c3"}

var addrs = map[string]string{"c1": "10.89.0.11", "c2": "10.89.0.12", "c3": "10.89.0.13"}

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

func rng() *rand.Rand {
	s := uint64(atoiDef(os.Getenv("HYDO_SEED"), 0))
	return rand.New(rand.NewPCG(s, uint64(cmdID())))
}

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

// console writes one line to the guest's console.
func console(line string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0)
	if err != nil {
		return
	}
	defer f.Close()
	f.WriteString(line + "\n")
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

// hrec writes one history record: HYDO-HIST <history> <process> <type> <time> <args>.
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
// (A=cs.write_acked+<ms>:powerloss-c2, hydo explore --reactive-at cs.write_acked@20).
func event(id string) {
	console(fmt.Sprintf("HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}", id))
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

func (a answer) text() string {
	if a.err != nil {
		return a.err.Error()
	}
	s := strings.TrimSpace(string(a.body))
	if len(s) > 240 {
		s = s[:240] + "..."
	}
	return fmt.Sprintf("HTTP %d %s", a.status, s)
}

func (a answer) isTrue() bool {
	return a.err == nil && a.status == 200 && strings.TrimSpace(string(a.body)) == "true"
}

func call(node, method, path string, body []byte, timeout time.Duration) answer {
	cl := &http.Client{Timeout: timeout, Transport: &http.Transport{DisableKeepAlives: true}}
	var rd io.Reader
	if body != nil {
		rd = bytes.NewReader(body)
	}
	host := node
	if a, ok := addrs[node]; ok {
		host = a
	}
	req, err := http.NewRequest(method, "http://"+host+":"+port+path, rd)
	if err != nil {
		return answer{err: err}
	}
	res, err := cl.Do(req)
	if err != nil {
		return answer{err: err}
	}
	defer res.Body.Close()
	b, err := io.ReadAll(res.Body)
	if err != nil {
		return answer{status: res.StatusCode, err: err}
	}
	return answer{status: res.StatusCode, body: b}
}

type kvEntry struct {
	Key         string
	Value       string // base64
	ModifyIndex uint64
	Session     string
}

func (e kvEntry) val() string {
	b, err := base64.StdEncoding.DecodeString(e.Value)
	if err != nil {
		return "?"
	}
	return string(b)
}

// get reads one key through node in a mode ("consistent", "stale" or "" for the default):
// its value ("-" when the key does not exist), its ModifyIndex, and whether the read answered.
func get(node, key, mode string) (string, uint64, bool, string) {
	q := ""
	if mode != "" {
		q = "?" + mode
	}
	a := call(node, "GET", "/v1/kv/"+key+q, nil, 10*time.Second)
	if a.err == nil && a.status == 404 {
		return "-", 0, true, ""
	}
	if a.err != nil || a.status != 200 {
		return "", 0, false, a.text()
	}
	var es []kvEntry
	if json.Unmarshal(a.body, &es) != nil || len(es) != 1 {
		return "", 0, false, "unreadable answer: " + a.text()
	}
	return es[0].val(), es[0].ModifyIndex, true, ""
}

// ---- the history w ----

var kindLetter = map[string]string{"put": "p", "cas": "c", "delete": "d", "txn": "t", "cdel": "x"}

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	f := strings.SplitN(id, ".", 4)
	if len(f) != 4 {
		return op{}, false
	}
	s, err := strconv.Atoi(f[2])
	if err != nil {
		return op{}, false
	}
	return op{f[0], f[1], s, f[3]}, true
}

type keyState struct {
	seq int
	val string
}

func lock(key string) bool {
	os.MkdirAll(filepath.Join(stateDir, "lock"), 0o755)
	f, err := os.OpenFile(filepath.Join(stateDir, "lock", key), os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0o644)
	if err != nil {
		return false
	}
	f.Close()
	return true
}

func unlock(key string) { os.Remove(filepath.Join(stateDir, "lock", key)) }

func loadState(key string) (keyState, bool) {
	b, err := os.ReadFile(filepath.Join(stateDir, "keys", key))
	if err != nil {
		return keyState{}, false
	}
	f := strings.Fields(string(b))
	if len(f) != 2 {
		return keyState{}, false
	}
	return keyState{atoiDef(f[0], 0), f[1]}, true
}

func saveState(key string, s keyState) {
	os.MkdirAll(filepath.Join(stateDir, "keys"), 0o755)
	os.WriteFile(filepath.Join(stateDir, "keys", key), []byte(fmt.Sprintf("%d %s", s.seq, s.val)), 0o644)
}

func retire(key string) { os.Remove(filepath.Join(stateDir, "keys", key)) }

// pickKey locks a known key: want "live" for a key that exists, "dead" for a deleted one,
// "any" for either.
func pickKey(r *rand.Rand, want string) (string, keyState) {
	ents, _ := os.ReadDir(filepath.Join(stateDir, "keys"))
	var ks []string
	for _, e := range ents {
		ks = append(ks, e.Name())
	}
	sort.Strings(ks)
	r.Shuffle(len(ks), func(i, j int) { ks[i], ks[j] = ks[j], ks[i] })
	ok := func(s keyState) bool { return want == "any" || (want == "dead") == (s.val == "-") }
	for _, k := range ks {
		s, found := loadState(k)
		if !found || !ok(s) {
			continue
		}
		if lock(k) {
			if s2, found := loadState(k); found && ok(s2) {
				return k, s2
			}
			unlock(k)
		}
	}
	return "", keyState{}
}

// proc is the history's process token of an operation: <cmd>#<i> for the i-th key of a
// transaction, so that each key's completion closes its own send (hydo guide messages).
func proc(o op) string {
	if o.kind == "t" {
		if i := strings.LastIndex(o.key, "x"); i >= 0 {
			return fmt.Sprintf("%d#%s", cmdID(), o.key[i+1:])
		}
	}
	return strconv.Itoa(cmdID())
}

func begin(ops []op) {
	for _, o := range ops {
		appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
		hrec("w", proc(o), "invoke", "send", "w", o.id())
	}
}

func finish(o op, oc, why string, before keyState, hadBefore bool) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	switch oc {
	case "ack":
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
		saveState(o.key, keyState{o.seq, o.val})
	case "failed":
		if hadBefore {
			saveState(o.key, before)
		}
	default:
		retire(o.key)
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", proc(o), t, "send", "w", o.id())
	if oc == "ack" {
		event("cs.write_acked")
	} else {
		fmt.Fprintf(os.Stderr, "csc: %s: %s: %s\n", o.id(), oc, why)
	}
}

// outcome turns a KV write's answer into ack, failed or unknown, with a reason.
func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.isTrue():
		return "ack", ""
	case a.status == 200 && strings.TrimSpace(string(a.body)) == "false":
		return "failed", "check-and-set refused"
	case a.status == 500 && strings.Contains(string(a.body), "No cluster leader"):
		return "failed", a.text()
	}
	return "unknown", a.text()
}

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	node := nodes[r.IntN(len(nodes))]
	tag := fmt.Sprintf("w%d", c)
	via := " (through " + node + ")"
	switch kind {
	case "txn":
		n := 2 + r.IntN(2)
		var ops []op
		var tops []any
		for i := 0; i < n; i++ {
			key := fmt.Sprintf("k%dx%d", c, i+1)
			if !lock(key) {
				continue
			}
			defer unlock(key)
			ops = append(ops, op{"t", key, 1, tag})
			tops = append(tops, map[string]any{"KV": map[string]any{"Verb": "set", "Key": key,
				"Value": base64.StdEncoding.EncodeToString([]byte(tag))}})
		}
		if len(ops) == 0 {
			return 0
		}
		body, _ := json.Marshal(tops)
		begin(ops)
		a := call(node, "PUT", "/v1/txn", body, 30*time.Second)
		oc, why := "unknown", a.text()
		switch {
		case a.err == nil && a.status == 200:
			oc, why = "ack", ""
		case a.err == nil && a.status == 409:
			oc = "failed"
		case a.err == nil && a.status == 500 && strings.Contains(string(a.body), "No cluster leader"):
			oc = "failed"
		}
		for _, o := range ops {
			finish(o, oc, why+via, keyState{}, false)
		}
		return 0
	case "put":
		// a new key half of the time, else an existing (or deleted) one
		var key string
		var s keyState
		had := false
		if r.IntN(2) == 0 {
			key, s = pickKey(r, "any")
			had = key != ""
		}
		if key == "" {
			key = fmt.Sprintf("k%d", c)
			if !lock(key) {
				return 0
			}
		}
		defer unlock(key)
		o := op{"p", key, s.seq + 1, tag}
		begin([]op{o})
		oc, why := outcome(call(node, "PUT", "/v1/kv/"+key, []byte(tag), 30*time.Second))
		finish(o, oc, why+via, s, had)
		return 0
	}
	key, s := pickKey(r, "live")
	if key == "" {
		return 0
	}
	defer unlock(key)
	v := tag
	if kind == "delete" || kind == "cdel" {
		v = "-"
	}
	o := op{kindLetter[kind], key, s.seq + 1, v}
	path := "/v1/kv/" + key
	if kind == "cas" || kind == "cdel" {
		got, idx, ok, why := get(node, key, "consistent")
		if !ok {
			fmt.Fprintf(os.Stderr, "csc: %s: the read before the check-and-set did not answer: %s%s\n", key, why, via)
			return 0
		}
		if got != s.val {
			stale(key, s.val, got, "consistent", node, "the read before a check-and-set")
			return 0
		}
		path += fmt.Sprintf("?cas=%d", idx)
	}
	var a answer
	begin([]op{o})
	switch kind {
	case "cas":
		a = call(node, "PUT", path, []byte(tag), 30*time.Second)
	case "delete", "cdel":
		a = call(node, "DELETE", path, nil, 30*time.Second)
	}
	oc, why := outcome(a)
	finish(o, oc, why+via, s, true)
	return 0
}

// stale records a consistent read that did not return the last acknowledged value of a key that
// no write had in flight (for the check reads).
func stale(key, want, got, mode, node, what string) {
	line := fmt.Sprintf("%s: %s at ?%s through %s returned %s; its last acknowledged write left %s", key, what, mode, node, got, want)
	os.MkdirAll(stateDir, 0o755)
	appendLine(filepath.Join(stateDir, "stale"), line)
	console("csc: stale read: " + line)
}

// read reads a key whose last write was acknowledged, with no write of it in flight, at
// ?consistent through a server that the seed picks. A different value is a stale read.
func read() int {
	r := rng()
	node := nodes[r.IntN(len(nodes))]
	key, s := pickKey(r, "any")
	if key == "" {
		return 0
	}
	defer unlock(key)
	got, _, ok, why := get(node, key, "consistent")
	if !ok {
		fmt.Fprintf(os.Stderr, "csc: read %s through %s: %s\n", key, node, why)
		return 0
	}
	if got != s.val {
		stale(key, s.val, got, "consistent", node, "a read")
	}
	return 0
}

// ---- sessions and locks ----

// lockCmd creates a session with a TTL of 10 s through a server that the seed picks, takes the
// lock key lock/<n> with it, and then either releases the lock and destroys the session, or
// leaves both, as a client that stopped does: the session's TTL then must end it (Consul
// invalidates a session within twice its TTL) and its lock must be released.
func lockCmd() int {
	r := rng()
	c := cmdID()
	node := nodes[r.IntN(len(nodes))]
	body := []byte(fmt.Sprintf(`{"Name":"s%d","TTL":"10s","LockDelay":"1s","Behavior":"release","Checks":[]}`, c))
	a := call(node, "PUT", "/v1/session/create", body, 20*time.Second)
	var sid struct{ ID string }
	if a.err != nil || a.status != 200 || json.Unmarshal(a.body, &sid) != nil || sid.ID == "" {
		fmt.Fprintf(os.Stderr, "csc: session create through %s: %s\n", node, a.text())
		if a.err != nil || a.status != 200 {
			// unknown: a session may exist; the TTL ends it, which the check sessions judges
			appendLine(filepath.Join(stateDir, "sessions-unknown"), fmt.Sprintf("s%d %s", c, uptimeNs()))
		}
		return 0
	}
	os.MkdirAll(stateDir, 0o755)
	appendLine(filepath.Join(stateDir, "sessions"), fmt.Sprintf("%s s%d %s", sid.ID, c, uptimeNs()))
	lk := fmt.Sprintf("lock/%d", r.IntN(3))
	a = call(node, "PUT", "/v1/kv/"+lk+"?acquire="+sid.ID, []byte(fmt.Sprintf("s%d", c)), 20*time.Second)
	got := a.isTrue()
	fmt.Fprintf(os.Stderr, "csc: s%d acquire %s through %s: %s\n", c, lk, node, a.text())
	if got {
		event("cs.lock_acquired")
	}
	if r.IntN(2) == 0 {
		return 0 // the client stops: the session's TTL must end it
	}
	time.Sleep(time.Duration(500+r.IntN(1500)) * time.Millisecond)
	if got {
		a = call(node, "PUT", "/v1/kv/"+lk+"?release="+sid.ID, nil, 20*time.Second)
		fmt.Fprintf(os.Stderr, "csc: s%d release %s: %s\n", c, lk, a.text())
	}
	a = call(node, "PUT", "/v1/session/destroy/"+sid.ID, nil, 20*time.Second)
	fmt.Fprintf(os.Stderr, "csc: s%d destroy: %s\n", c, a.text())
	return 0
}

// ---- the read-back ----

func opsByKey() (map[string][]op, map[string]string) {
	by := map[string][]op{}
	oc := map[string]string{}
	for _, l := range readLines(os.Getenv("HYDO_OUTCOMES")) {
		f := strings.Fields(l)
		if len(f) != 2 {
			continue
		}
		o, ok := parseID(f[0])
		if !ok {
			continue
		}
		if _, seen := oc[f[0]]; !seen {
			by[o.key] = append(by[o.key], o)
		}
		oc[f[0]] = f[1]
	}
	for k := range by {
		sort.SliceStable(by[k], func(i, j int) bool { return by[k][i].seq < by[k][j].seq })
	}
	return by, oc
}

func sortedKeys(by map[string][]op) []string {
	var ks []string
	for k := range by {
		ks = append(ks, k)
	}
	sort.Strings(ks)
	return ks
}

// leaderEverywhere is true when every server answers /v1/status/leader with the same leader.
func leaderEverywhere() (bool, string) {
	var ls []string
	for _, n := range nodes {
		a := call(n, "GET", "/v1/status/leader", nil, 5*time.Second)
		l := strings.Trim(strings.TrimSpace(string(a.body)), `"`)
		if a.err != nil || a.status != 200 || l == "" {
			return false, n + ": " + a.text()
		}
		ls = append(ls, l)
	}
	if ls[0] != ls[1] || ls[1] != ls[2] {
		return false, "the servers name different leaders: " + strings.Join(ls, " ")
	}
	return true, ls[0]
}

func waitLeader(until time.Time) (bool, string) {
	for {
		ok, why := leaderEverywhere()
		if ok || time.Now().After(until) {
			return ok, why
		}
		time.Sleep(2 * time.Second)
	}
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	keys := sortedKeys(by)
	os.MkdirAll(stateDir, 0o755)
	if ok, why := waitLeader(time.Now().Add(150 * time.Second)); !ok {
		fmt.Println("no read-back: the three servers did not agree on a leader within 150 s:", why)
		os.WriteFile(filepath.Join(stateDir, "noleader"), []byte(why+"\n"), 0o644)
		return 0
	}
	have := map[string]string{}
	for _, k := range keys {
		for t := 0; t < 10; t++ {
			v, _, ok, _ := get(nodes[t%3], k, "consistent")
			if ok {
				have[k] = v
				break
			}
			time.Sleep(2 * time.Second)
		}
	}
	var ids, items []string
	odd := 0
	for _, k := range keys {
		ops := by[k]
		v, read := have[k]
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
			cand["-"] = true
			// a key that existed before its first write here: never the case, kept safe
			if ops[0].seq > 1 {
				cand["?"] = true
			}
		}
		for i, o := range ops {
			if i > lastAck && oc[o.id()] == "unknown" {
				cand[o.val] = true
			}
		}
		// a failed write of a key whose earlier writes failed too leaves the key's value before
		// them; with no acknowledged write, a put that failed leaves the key absent
		for i, o := range ops {
			it := o.id()
			switch oc[o.id()] {
			case "ack":
				it += ";s=ok"
				if i == lastAck && read {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the key holds "+v)
					}
				}
			case "failed":
				it += ";s=fail;e=refused"
				if read && v == o.val && o.val != "-" && !cand[v] {
					it += ";f=1"
				}
			default:
				it += ";s=info"
			}
			ids, items = append(ids, o.id()), append(items, it)
		}
		if !read {
			if odd++; odd <= 10 {
				fmt.Printf("%s: no read at ?consistent answered\n", k)
			}
		} else if !cand[v] {
			var cs []string
			for x := range cand {
				cs = append(cs, x)
			}
			sort.Strings(cs)
			if odd++; odd <= 10 {
				fmt.Printf("%s holds %s, which no acknowledged or unknown write left there (expected %s)\n", k, v, strings.Join(cs, " or "))
			}
		}
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d keys at ?consistent\n", len(items), len(have))
	return 0
}

// ---- the checks ----

// checkReads: no consistent read during the run returned a value other than the last
// acknowledged one.
func checkReads() int {
	ls := readLines(filepath.Join(stateDir, "stale"))
	if len(ls) == 0 {
		return 0
	}
	fmt.Printf("%d consistent reads returned an older value than the last acknowledged write:\n", len(ls))
	for i, l := range ls {
		if i < 10 {
			fmt.Println(" ", l)
		}
	}
	return 1
}

// checkConverge (an eventually_ check): every server's own copy (?stale) of every key equals the
// value at ?consistent.
func checkConverge() int {
	if ok, why := leaderEverywhere(); !ok {
		fmt.Println("the servers do not agree on a leader:", why)
		return 1
	}
	by, _ := opsByKey()
	var dv []string
	for _, k := range sortedKeys(by) {
		want, _, ok, why := get(nodes[0], k, "consistent")
		if !ok {
			fmt.Println("no consistent read:", k, why)
			return 1
		}
		for _, n := range nodes {
			v, _, ok, why := get(n, k, "stale")
			if !ok {
				dv = append(dv, fmt.Sprintf("%s: %s did not answer (%s)", k, n, why))
			} else if v != want {
				dv = append(dv, fmt.Sprintf("%s: %s holds %s, the leader %s", k, n, v, want))
			}
		}
	}
	if len(dv) == 0 {
		return 0
	}
	fmt.Printf("%d copies differ from the consistent value:\n", len(dv))
	for i, l := range dv {
		if i < 10 {
			fmt.Println(" ", l)
		}
	}
	return 1
}

type session struct {
	ID, Name, TTL string
	CreateIndex   uint64
}

// checkSessions (an eventually_ check): every session of the run has ended (each had a TTL of
// 10 s, and the run's clients destroyed or left it), and no lock key names a session that does
// not exist.
func checkSessions() int {
	var bad []string
	for _, n := range nodes {
		a := call(n, "GET", "/v1/session/list?consistent", nil, 10*time.Second)
		var ss []session
		if a.err != nil || a.status != 200 || json.Unmarshal(a.body, &ss) != nil {
			fmt.Println("no session list through", n, a.text())
			return 1
		}
		live := map[string]bool{}
		for _, s := range ss {
			live[s.ID] = true
			if strings.HasPrefix(s.Name, "s") {
				bad = append(bad, fmt.Sprintf("through %s: session %s (%s, TTL %s, created at index %d) still exists", n, s.Name, s.ID, s.TTL, s.CreateIndex))
			}
		}
		a = call(n, "GET", "/v1/kv/lock/?recurse&consistent", nil, 10*time.Second)
		var es []kvEntry
		if a.err == nil && a.status == 200 && json.Unmarshal(a.body, &es) == nil {
			for _, e := range es {
				if e.Session != "" && !live[e.Session] {
					bad = append(bad, fmt.Sprintf("through %s: %s is held by session %s, which does not exist", n, e.Key, e.Session))
				}
			}
		}
		if len(bad) > 0 {
			break
		}
	}
	if len(bad) == 0 {
		return 0
	}
	fmt.Printf("%d sessions or locks outlived their TTL:\n", len(bad))
	for i, l := range bad {
		if i < 10 {
			fmt.Println(" ", l)
		}
	}
	return 1
}

// checkServes (an eventually_ check): every server writes a key of its own and reads it back at
// ?consistent.
func checkServes() int {
	for _, n := range nodes {
		k := "serves/" + n
		v := fmt.Sprintf("v%s", uptimeNs())
		a := call(n, "PUT", "/v1/kv/"+k, []byte(v), 10*time.Second)
		if !a.isTrue() {
			fmt.Printf("%s does not take a write: %s\n", n, a.text())
			return 1
		}
		got, _, ok, why := get(n, k, "consistent")
		if !ok || got != v {
			fmt.Printf("%s does not read its write back: %s %s\n", n, got, why)
			return 1
		}
	}
	return 0
}

// ---- setup ----

func cmdReady(addr string) int {
	a := call(addr, "GET", "/v1/status/leader", nil, 4*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func cmdInit() int {
	until := time.Now().Add(150 * time.Second)
	for {
		ok, why := leaderEverywhere()
		if ok {
			a := call("c1", "GET", "/v1/operator/raft/configuration", nil, 5*time.Second)
			var cfg struct{ Servers []struct{ Voter bool } }
			n := 0
			if a.err == nil && a.status == 200 && json.Unmarshal(a.body, &cfg) == nil {
				for _, s := range cfg.Servers {
					if s.Voter {
						n++
					}
				}
			}
			if n == 3 && call("c1", "PUT", "/v1/kv/probe", []byte("ready"), 10*time.Second).isTrue() {
				fmt.Println("three voters, leader", why)
				return 0
			}
			why = fmt.Sprintf("%d voters", n)
		}
		if time.Now().After(until) {
			fmt.Println("the cluster did not form within 150 s:", why)
			return 1
		}
		time.Sleep(time.Second)
	}
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: csc ready|init|op|read|lock|readback|check|raw ...")
		os.Exit(2)
	}
	var rc int
	switch os.Args[1] {
	case "ready":
		rc = cmdReady(os.Args[2])
	case "init":
		rc = cmdInit()
	case "op":
		rc = runOp(os.Args[2])
	case "read":
		rc = read()
	case "lock":
		rc = lockCmd()
	case "readback":
		rc = readBack()
	case "check":
		switch os.Args[2] {
		case "reads":
			rc = checkReads()
		case "converge":
			rc = checkConverge()
		case "sessions":
			rc = checkSessions()
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "raw":
		var body []byte
		if len(os.Args) > 5 {
			body = []byte(os.Args[5])
		}
		a := call(os.Args[2], os.Args[3], os.Args[4], body, 30*time.Second)
		fmt.Println(a.text())
	default:
		rc = 2
	}
	os.Exit(rc)
}
