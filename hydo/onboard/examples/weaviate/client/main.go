// wvc is the test client of the Weaviate example: the cluster's setup, the workload's writes,
// the reads during the run, the read-back and the final checks. It speaks Weaviate's REST API
// with net/http and sends each request once, without retries.
//
//	wvc ready <addr>      the node at <addr> answers /v1/.well-known/live (a readiness check)
//	wvc init              wait until /v1/nodes lists three healthy nodes, create the collections
//	wvc op <kind>         one write of the history w; the composer's HYDO_* variables drive it
//	wvc read              every node's own copy of a few keys (anytime_read), logged only
//	wvc collection        create the collection C<cmd> (serial_driver_collection)
//	wvc customer          add the per-customer shard u<cmd> to the collection MT (serial_driver_customer)
//	wvc scale             change Item's replication factor between 3 and 2 (serial_driver_scale)
//	wvc move              move a replica of one of Item's shards to the node without one (serial_driver_move)
//	wvc seq               insert k9000, delete it, and insert it again later (parallel_driver_seq);
//	                      with WVC_SEQ=replace, k9001 deleted through w2 and at once inserted again through w1
//	wvc readback          the final: of the messages check: the replicas compared, then each
//	                      write's effect, read back at consistency level ALL
//	wvc check <rule>      one check: converge, serves
//	wvc raw <node> <method> <path> [<body>]   one request (for a look by hand)
//
// The nodes are w1, w2 and w3 (10.89.0.11 to .13), with the REST API on port 8080. A write goes
// to a node that the seed picks, which coordinates it over the collection's three replicas.
//
// The collection Item has replication factor 3, asynchronous replication on, and the default
// deletion strategy (TimeBasedResolution). Its objects have the properties k (the key) and v
// (the value) and a vector of 4 numbers. A key is a register: its value is the tag w<cmd> of
// the write that last set it, or "-" when the object does not exist. Object k<n> has the UUID
// 00000000-0000-4000-8000-<n in 12 hex digits>.
//
// The history w (a messages check): writes, one id each: <letter>.<key>.<seq>.<value>.
//
//	insert   i  POST /v1/objects of a new key
//	reinsert r  POST /v1/objects of a key whose object was deleted (the same UUID again)
//	update   u  PUT /v1/objects/Item/<uuid>, the whole object replaced
//	merge    m  PATCH /v1/objects/Item/<uuid>, the property v changed
//	delete   d  DELETE /v1/objects/Item/<uuid>
//	batch    b  POST /v1/batch/objects of 2 or 3 new keys: one send per object, each with b
//
// Each write asks for consistency level QUORUM, one in four for ALL (WVC_LEVEL overrides it).
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx answer (and for a
// batch, an object without errors) acknowledges; a 422 fails; every other answer, a timeout and
// no answer are unknown, because a write that did not reach its level may still be on a replica.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"
)

const (
	port     = "8080"
	stateDir = "/tmp/wvc"
	class    = "Item"
)

var nodes = []string{"w1", "w2", "w3"}

var addrs = map[string]string{"w1": "10.89.0.11", "w2": "10.89.0.12", "w3": "10.89.0.13"}

func envDef(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

func atoiDef(s string, d int) int {
	if v, err := strconv.Atoi(s); err == nil {
		return v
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
// (A=wv.write_acked+<ms>:powerloss-w2, hydo explore --reactive-at wv.write_acked@20).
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
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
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

func uuidOf(key string) string {
	n := atoiDef(strings.TrimPrefix(strings.SplitN(key, "x", 2)[0], "k"), 0)
	sub := 0
	if i := strings.Index(key, "x"); i >= 0 {
		sub = atoiDef(key[i+1:], 0)
	}
	return fmt.Sprintf("00000000-0000-4000-8000-%06x%06x", sub, n)
}

func vec(r *rand.Rand) []float64 {
	v := make([]float64, 4)
	for i := range v {
		v[i] = float64(r.IntN(1000)) / 1000
	}
	return v
}

func object(key, val string, r *rand.Rand) map[string]any {
	return map[string]any{"class": class, "id": uuidOf(key),
		"properties": map[string]any{"k": key, "v": val}, "vector": vec(r)}
}

// ---- the history w ----

var kindLetter = map[string]string{"insert": "i", "reinsert": "r", "update": "u", "merge": "m", "delete": "d", "batch": "b"}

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

// pickKey locks a known key: want "live" for a key whose object exists, "dead" for a deleted one.
func pickKey(r *rand.Rand, want string) (string, keyState) {
	ents, _ := os.ReadDir(filepath.Join(stateDir, "keys"))
	var ks []string
	for _, e := range ents {
		ks = append(ks, e.Name())
	}
	sort.Strings(ks)
	r.Shuffle(len(ks), func(i, j int) { ks[i], ks[j] = ks[j], ks[i] })
	ok := func(s keyState) bool { return (want == "dead") == (s.val == "-") }
	for _, k := range ks {
		if k == "k9000" || k == "k9001" { // parallel_driver_seq's keys, written by it alone
			continue
		}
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

// proc is the history's process token of an operation: <cmd>#<i> for the i-th object of a
// batch, so that each object's completion closes its own send (hydo guide messages).
func proc(o op) string {
	if o.kind == "b" {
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
		event("wv.write_acked")
	} else {
		fmt.Fprintf(os.Stderr, "wvc: %s: %s: %s\n", o.id(), oc, why)
	}
}

// outcome turns a write's answer into ack, failed or unknown, with a reason.
func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status >= 200 && a.status < 300:
		return "ack", ""
	case a.status == 422:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

func level(r *rand.Rand) string {
	if l := os.Getenv("WVC_LEVEL"); l != "" {
		return l
	}
	if r.IntN(4) == 0 {
		return "ALL"
	}
	return "QUORUM"
}

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	node := nodes[r.IntN(len(nodes))]
	lv := level(r)
	tag := fmt.Sprintf("w%d", c)
	q := "?consistency_level=" + lv
	via := " (through " + node + " at " + lv + ")"
	switch kind {
	case "batch":
		n := 2 + r.IntN(2)
		var ops []op
		var objs []any
		for i := 0; i < n; i++ {
			key := fmt.Sprintf("k%dx%d", c, i+1)
			if !lock(key) {
				continue
			}
			defer unlock(key)
			ops = append(ops, op{"b", key, 1, tag})
			objs = append(objs, object(key, tag, r))
		}
		if len(ops) == 0 {
			return 0
		}
		body, _ := json.Marshal(map[string]any{"objects": objs})
		begin(ops)
		a := call(node, "POST", "/v1/batch/objects"+q, body, 30*time.Second)
		oc, why := outcome(a)
		var res []struct {
			ID     string `json:"id"`
			Result struct {
				Errors *struct {
					Error []struct {
						Message string `json:"message"`
					} `json:"error"`
				} `json:"errors"`
			} `json:"result"`
		}
		errs := map[string]string{}
		if oc == "ack" {
			if json.Unmarshal(a.body, &res) != nil || len(res) != len(ops) {
				oc, why = "unknown", "the batch's answer does not list every object: "+a.text()
			} else {
				for _, x := range res {
					if x.Result.Errors != nil && len(x.Result.Errors.Error) > 0 {
						errs[x.ID] = x.Result.Errors.Error[0].Message
					}
				}
			}
		}
		for _, o := range ops {
			if e, bad := errs[uuidOf(o.key)]; bad && oc == "ack" {
				finish(o, "unknown", e+via, keyState{}, false)
				continue
			}
			finish(o, oc, why+via, keyState{}, false)
		}
		return 0
	case "insert":
		key := fmt.Sprintf("k%d", c)
		if !lock(key) {
			return 0
		}
		defer unlock(key)
		o := op{"i", key, 1, tag}
		body, _ := json.Marshal(object(key, tag, r))
		begin([]op{o})
		oc, why := outcome(call(node, "POST", "/v1/objects"+q, body, 30*time.Second))
		finish(o, oc, why+via, keyState{}, false)
		return 0
	}
	want := "live"
	if kind == "reinsert" {
		want = "dead"
	}
	key, s := pickKey(r, want)
	if key == "" {
		return 0
	}
	defer unlock(key)
	v := tag
	if kind == "delete" {
		v = "-"
	}
	o := op{kindLetter[kind], key, s.seq + 1, v}
	path := "/v1/objects/" + class + "/" + uuidOf(key) + q
	var a answer
	begin([]op{o})
	switch kind {
	case "reinsert":
		body, _ := json.Marshal(object(key, tag, r))
		a = call(node, "POST", "/v1/objects"+q, body, 30*time.Second)
	case "update":
		body, _ := json.Marshal(object(key, tag, r))
		a = call(node, "PUT", path, body, 30*time.Second)
	case "merge":
		body, _ := json.Marshal(map[string]any{"class": class, "id": uuidOf(key), "properties": map[string]any{"v": tag}})
		a = call(node, "PATCH", path, body, 30*time.Second)
	case "delete":
		a = call(node, "DELETE", path, nil, 30*time.Second)
	}
	oc, why := outcome(a)
	if a.err == nil && a.status == 404 {
		// the object of an acknowledged write is not there: logged, and left to the read-back
		console(fmt.Sprintf("wvc: %s answered 404 for %s through %s at %s", kind, key, node, lv))
	}
	finish(o, oc, why+via, s, true)
	return 0
}

// seqOp writes one op of parallel_driver_seq's key through node at the level lv and records it
// in the history w.
func seqOp(node string, o op, method, path string, body []byte, before keyState, had bool, lv string) bool {
	begin([]op{o})
	a := call(node, method, path+"?consistency_level="+lv, body, 30*time.Second)
	oc, why := outcome(a)
	finish(o, oc, why+" (seq through "+node+" at "+lv+")", before, had)
	full := a.text()
	if a.err == nil {
		full = fmt.Sprintf("HTTP %d %s", a.status, strings.TrimSpace(string(a.body)))
		if len(full) > 1500 {
			full = full[:1500] + "..."
		}
	}
	console(fmt.Sprintf("wvc: seq %s through %s at %s: %s", o.id(), node, lv, full))
	return oc == "ack"
}

// seq (WVC_SEQ=yes, parallel_driver_seq) writes the key k9000 through w1 in three phases: an
// insert at ALL in a round before 10, a delete at ALL in a round from 10 to 13, and an insert of
// the same UUID again at QUORUM in a round from 16 on. A schedule puts a clock step back between
// the delete and the new insert (T=14:-5) and a pause of w3 over the new insert (P=w3@16+4).
func seq() int {
	switch envDef("WVC_SEQ", "no") {
	case "replace":
		return replace()
	case "yes":
	default:
		return 0
	}
	key := "k9000"
	if !lock(key) {
		return 0
	}
	defer unlock(key)
	round := atoiDef(os.Getenv("HYDO_ROUND"), 0)
	r := rng()
	st := filepath.Join(stateDir, "seq")
	b, _ := os.ReadFile(st)
	phase := strings.TrimSpace(string(b))
	tag := fmt.Sprintf("w%d", cmdID())
	s, _ := loadState(key)
	switch {
	case phase == "" && round < 10:
		body, _ := json.Marshal(object(key, tag, r))
		ok := seqOp("w1", op{"i", key, 1, tag}, "POST", "/v1/objects", body, keyState{}, false, "ALL")
		os.WriteFile(st, []byte(map[bool]string{true: "1", false: "x"}[ok]), 0o644)
	case phase == "1" && round >= 10 && round <= 13:
		ok := seqOp("w1", op{"d", key, s.seq + 1, "-"}, "DELETE", "/v1/objects/"+class+"/"+uuidOf(key), nil, s, true, "ALL")
		os.WriteFile(st, []byte(map[bool]string{true: "2", false: "x"}[ok]), 0o644)
	case phase == "2" && round >= 16:
		body, _ := json.Marshal(object(key, tag, r))
		seqOp("w1", op{"r", key, s.seq + 1, tag}, "POST", "/v1/objects", body, s, true, "QUORUM")
		os.WriteFile(st, []byte("3"), 0o644)
	}
	return 0
}

// replace (WVC_SEQ=replace, parallel_driver_seq) is a client that replaces an object by deleting
// it and inserting it again with the same UUID, through two nodes behind a load balancer: it
// inserts k9001 at ALL through w1 in a round before 10, and in its first round from 12 on it
// deletes k9001 at ALL through w2 and at once inserts it again at QUORUM through w1. A schedule
// cuts the link between w1 and w3 over the second round (N=w1-w3@11-20:loss,100%), so that w3
// gets the delete through w2 but not the new insert, and gives w2's own clock an offset ahead of
// w1's (T=w2@1:20ms, skew/hydo.yaml). The console line "wvc: replace" has the guest's clock at
// each step and the new object's lastUpdateTimeUnix as w1 stored it.
func replace() int {
	key := "k9001"
	if !lock(key) {
		return 0
	}
	defer unlock(key)
	round := atoiDef(os.Getenv("HYDO_ROUND"), 0)
	r := rng()
	st := filepath.Join(stateDir, "replace")
	b, _ := os.ReadFile(st)
	phase := strings.TrimSpace(string(b))
	tag := fmt.Sprintf("w%d", cmdID())
	s, _ := loadState(key)
	switch {
	case phase == "" && round < 10:
		body, _ := json.Marshal(object(key, tag, r))
		ok := seqOp("w1", op{"i", key, 1, tag}, "POST", "/v1/objects", body, keyState{}, false, "ALL")
		os.WriteFile(st, []byte(map[bool]string{true: "1", false: "x"}[ok]), 0o644)
	case phase == "1" && round >= 12:
		os.WriteFile(st, []byte("2"), 0o644)
		t0 := time.Now().UnixMilli()
		ok := seqOp("w2", op{"d", key, s.seq + 1, "-"}, "DELETE", "/v1/objects/"+class+"/"+uuidOf(key), nil, s, true, "ALL")
		t1 := time.Now().UnixMilli()
		if !ok {
			return 0
		}
		s, _ = loadState(key)
		body, _ := json.Marshal(object(key, tag, r))
		ok = seqOp("w1", op{"r", key, s.seq + 1, tag}, "POST", "/v1/objects", body, s, true, "QUORUM")
		t2 := time.Now().UnixMilli()
		lu := "-"
		if ok {
			a := call("w1", "GET", "/v1/objects/"+class+"/"+uuidOf(key)+"?node_name=w1", nil, 10*time.Second)
			var o struct {
				LastUpdateTimeUnix int64 `json:"lastUpdateTimeUnix"`
			}
			if a.err == nil && a.status == 200 && json.Unmarshal(a.body, &o) == nil {
				lu = strconv.FormatInt(o.LastUpdateTimeUnix, 10)
			}
		}
		console(fmt.Sprintf("wvc: replace in round %d: delete sent at %d, answered at %d (+%d ms), insert answered at %d (+%d ms); the object's lastUpdateTimeUnix on w1 %s (guest clock, ms)",
			round, t0, t1, t1-t0, t2, t2-t1, lu))
		os.WriteFile(st, []byte("3"), 0o644)
	}
	return 0
}

// ---- reads ----

// getOne reads key's object; consistency "" with node reads that node's own copy. It returns
// the value ("-" when absent) and ok false when no certain answer came.
func getOne(node, key, consistency, onNode string) (string, bool, string) {
	p := "/v1/objects/" + class + "/" + uuidOf(key)
	var qs []string
	if consistency != "" {
		qs = append(qs, "consistency_level="+consistency)
	}
	if onNode != "" {
		qs = append(qs, "node_name="+onNode)
	}
	if len(qs) > 0 {
		p += "?" + strings.Join(qs, "&")
	}
	a := call(node, "GET", p, nil, 15*time.Second)
	if a.err != nil {
		return "", false, a.text()
	}
	if a.status == 404 {
		return "-", true, ""
	}
	if a.status != 200 {
		return "", false, a.text()
	}
	var o struct {
		Properties struct {
			V string `json:"v"`
		} `json:"properties"`
	}
	if json.Unmarshal(a.body, &o) != nil {
		return "", false, "not JSON: " + a.text()
	}
	if o.Properties.V == "" {
		return "?", true, ""
	}
	return o.Properties.V, true, ""
}

func healthy(node string) int {
	a := call(node, "GET", "/v1/nodes", nil, 10*time.Second)
	if a.err != nil || a.status != 200 {
		return 0
	}
	var d struct {
		Nodes []struct {
			Name   string `json:"name"`
			Status string `json:"status"`
		} `json:"nodes"`
	}
	if json.Unmarshal(a.body, &d) != nil {
		return 0
	}
	n := 0
	for _, x := range d.Nodes {
		if x.Status == "HEALTHY" {
			n++
		}
	}
	return n
}

func waitHealthy(until time.Time) bool {
	for {
		all := true
		for _, n := range nodes {
			if healthy(n) != 3 {
				all = false
				break
			}
		}
		if all {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(2 * time.Second)
	}
}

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
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}

// replicas reads each node's own copy of every key (node_name, through that node).
func replicas(keys []string) (map[string][3]string, []string) {
	out := map[string][3]string{}
	var bad []string
	for _, k := range keys {
		var vs [3]string
		for i, n := range nodes {
			v, ok, why := getOne(n, k, "", n)
			if !ok {
				v = "?"
				if len(bad) < 3 && !strings.Contains(why, "does not exist locally") {
					bad = append(bad, fmt.Sprintf("%s on %s: %s", k, n, why))
				}
			}
			vs[i] = v
		}
		out[k] = vs
	}
	return out, bad
}

// agree: the three replicas hold one value. With a replication factor below 3 a node without a
// replica of the object's shard answers a read with node_name with an error ("?"), and the
// nodes that answered must be at least the factor and hold one value.
func agree(vs [3]string) bool {
	f := atoiDef(envDef("WVC_FACTOR", "3"), 3)
	if f >= 3 {
		return vs[0] == vs[1] && vs[1] == vs[2] && vs[0] != "?"
	}
	var got []string
	for _, v := range vs {
		if v != "?" {
			got = append(got, v)
		}
	}
	if len(got) < f {
		return false
	}
	for _, v := range got {
		if v != got[0] {
			return false
		}
	}
	return true
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	keys := sortedKeys(by)
	os.MkdirAll(stateDir, 0o755)
	if !waitHealthy(time.Now().Add(150 * time.Second)) {
		fmt.Println("no read-back: the three nodes were not all HEALTHY within 150 s")
		os.WriteFile(filepath.Join(stateDir, "diverge"), []byte("unhealthy: the three nodes were not all HEALTHY within 150 s of the heal\n"), 0o644)
		return 0
	}
	if envDef("WVC_MOVE", "no") == "yes" {
		if ok, why := opsDone(time.Now().Add(180 * time.Second)); !ok {
			fmt.Println("replica moves still open 180 s after the heal:", why)
			os.WriteFile(filepath.Join(stateDir, "diverge"), []byte("unmoved: a replica move did not end within 180 s of the heal: "+why+"\n"), 0o644)
		}
	}
	if envDef("WVC_SCALE", "no") == "yes" {
		// the operator ends with the replication factor back at 3, once every operation ended
		if ok, why := opsDone(time.Now().Add(120 * time.Second)); !ok {
			fmt.Println("replication operations still open 120 s after the heal:", why)
		}
		if factorOf(class) != 3 {
			why, ok := scaleTo(nodes[0], 3)
			fmt.Println("scale back to 3:", ok, why)
		}
		if ok, why := opsDone(time.Now().Add(150 * time.Second)); !ok {
			fmt.Println("the scale back to 3 did not end within 150 s:", why)
			os.WriteFile(filepath.Join(stateDir, "diverge"), []byte("unscaled: the scale back to replication factor 3 did not end within 150 s: "+why+"\n"), 0o644)
		}
	}
	// 1. the replicas, before any read at ALL repairs them: asynchronous replication compares
	// the replicas every 30 s, so the read waits up to 240 s for them to agree
	start := time.Now()
	var rep map[string][3]string
	var bad []string
	for {
		rep, bad = replicas(keys)
		n := 0
		for _, k := range keys {
			if !agree(rep[k]) {
				n++
			}
		}
		if n == 0 || time.Since(start) > 240*time.Second {
			break
		}
		time.Sleep(10 * time.Second)
	}
	var dv []string
	for _, k := range keys {
		if vs := rep[k]; !agree(vs) {
			dv = append(dv, fmt.Sprintf("%s: w1=%s w2=%s w3=%s", k, vs[0], vs[1], vs[2]))
		}
	}
	for _, b := range bad {
		dv = append(dv, "unreadable "+b)
	}
	os.WriteFile(filepath.Join(stateDir, "diverge"), []byte(strings.Join(dv, "\n")), 0o644)
	fmt.Printf("replicas after %.0f s: %d of %d keys differ\n", time.Since(start).Seconds(), len(dv), len(keys))
	// 2. each key read at ALL (a read repair where they differ)
	have := map[string]string{}
	for _, k := range keys {
		var v string
		var ok bool
		for t := 0; t < 10 && !ok; t++ {
			v, ok, _ = getOne(nodes[t%3], k, "ALL", "")
			if !ok {
				time.Sleep(2 * time.Second)
			}
		}
		if ok {
			have[k] = v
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
			if ops[0].kind == "r" || ops[0].kind == "u" || ops[0].kind == "m" || ops[0].kind == "d" {
				// a key whose first write here is not its insert: never the case, kept safe
				cand["?"] = true
			}
		}
		for i, o := range ops {
			if i > lastAck && oc[o.id()] == "unknown" {
				cand[o.val] = true
			}
		}
		for i, o := range ops {
			it := o.id()
			switch oc[o.id()] {
			case "ack":
				it += ";s=ok"
				if i == lastAck && read {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the object holds "+v)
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
				fmt.Printf("%s: no read at ALL answered\n", k)
			}
		} else if !cand[v] {
			var cs []string
			for x := range cand {
				cs = append(cs, x)
			}
			sort.Strings(cs)
			if odd++; odd <= 10 {
				vs := rep[k]
				fmt.Printf("%s holds %s, which no acknowledged or unknown write left there (expected %s; replicas w1=%s w2=%s w3=%s)\n", k, v, strings.Join(cs, " or "), vs[0], vs[1], vs[2])
			}
		}
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d keys at ALL\n", len(items), len(have))
	return 0
}

// ---- the checks ----

func checkConverge() int {
	b, err := os.ReadFile(filepath.Join(stateDir, "diverge"))
	if err != nil {
		fmt.Println("no comparison of the replicas: the read-back did not run")
		return 2
	}
	s := strings.TrimSpace(string(b))
	if s == "" {
		fmt.Println("every key's three replicas agreed after the heal")
		return 0
	}
	ls := strings.Split(s, "\n")
	for i, l := range ls {
		if i < 10 {
			fmt.Println(l)
		}
	}
	fmt.Printf("%d keys' replicas still differ 240 s after the heal\n", len(ls))
	return 1
}

// targets are the collections and per-customer shards that the check serves writes to: every
// collection of the schema but Item, and every per-customer shard of MT, as the schema lists
// them (so a recovery boot after a power cut sees those that serial_driver_collection and
// serial_driver_customer created).
func targets() [][2]string {
	t := [][2]string{{"Probe", ""}}
	for _, n := range nodes {
		a := call(n, "GET", "/v1/schema", nil, 10*time.Second)
		if a.err != nil || a.status != 200 {
			continue
		}
		var d struct {
			Classes []struct {
				Class string `json:"class"`
			} `json:"classes"`
		}
		if json.Unmarshal(a.body, &d) != nil {
			continue
		}
		for _, c := range d.Classes {
			if c.Class != class && c.Class != "Probe" && c.Class != "MT" {
				t = append(t, [2]string{c.Class, ""})
			}
		}
		b := call(n, "GET", "/v1/schema/MT/tenants", nil, 10*time.Second)
		var ts []struct {
			Name string `json:"name"`
		}
		if b.err == nil && b.status == 200 && json.Unmarshal(b.body, &ts) == nil {
			for _, x := range ts {
				t = append(t, [2]string{"MT", x.Name})
			}
		}
		break
	}
	sort.Slice(t[1:], func(i, j int) bool { return t[1+i][0]+t[1+i][1] < t[1+j][0]+t[1+j][1] })
	return t
}

// checkServes writes an object at ALL through each node into Probe, every collection created
// during the run and every per-customer shard of MT added during the run.
func checkServes() int {
	r := rng()
	var bad []string
	start := time.Now()
	for ti, tg := range targets() {
		if time.Since(start) > 90*time.Second {
			bad = append(bad, "the writes took longer than 90 s")
			break
		}
		for i, n := range nodes {
			id := fmt.Sprintf("00000000-0000-4000-9000-%06x%06x", ti, 1+i)
			o := map[string]any{"class": tg[0], "id": id, "properties": map[string]any{"n": n}, "vector": vec(r)}
			q := "?consistency_level=ALL"
			if tg[1] != "" {
				o["tenant"] = tg[1]
				q += "&tenant=" + tg[1]
			}
			body, _ := json.Marshal(o)
			a := call(n, "PUT", "/v1/objects/"+tg[0]+"/"+id+q, body, 6*time.Second)
			if a.err == nil && a.status == 404 {
				a = call(n, "POST", "/v1/objects?consistency_level=ALL", body, 6*time.Second)
			}
			if a.err != nil || a.status/100 != 2 {
				name := tg[0]
				if tg[1] != "" {
					name += " shard " + tg[1]
				}
				bad = append(bad, fmt.Sprintf("a write at ALL into %s through %s: %s", name, n, a.text()))
				break
			}
		}
	}
	if len(bad) > 0 {
		for i, b := range bad {
			if i < 6 {
				fmt.Println(b)
			}
		}
		fmt.Printf("%d writes at ALL failed\n", len(bad))
		return 1
	}
	fmt.Println("a write at ALL through each node into every collection and per-customer shard was acknowledged")
	return 0
}

func classBody(c string, rf int, async bool, mt bool) []byte {
	rc := map[string]any{"factor": rf, "asyncEnabled": async}
	if ds := os.Getenv("WVC_DELETION"); ds != "" {
		rc["deletionStrategy"] = ds
	}
	props := []any{map[string]any{"name": "n", "dataType": []string{"text"}}}
	m := map[string]any{"class": c, "vectorizer": "none", "replicationConfig": rc, "properties": props}
	if mt {
		m["multiTenancyConfig"] = map[string]any{"enabled": true}
	}
	b, _ := json.Marshal(m)
	return b
}

// newCollection creates the collection C<cmd> with replication factor 3 (an operator's action)
// and writes nothing into it.
func newCollection() int {
	if envDef("WVC_CREATES", "yes") != "yes" {
		return 0
	}
	r := rng()
	c := fmt.Sprintf("C%d", cmdID())
	node := nodes[r.IntN(len(nodes))]
	a := call(node, "POST", "/v1/schema", classBody(c, atoiDef(envDef("WVC_FACTOR", "3"), 3), envDef("WVC_ASYNC", "yes") == "yes", false), 30*time.Second)
	if a.err != nil || a.status != 200 {
		fmt.Fprintf(os.Stderr, "wvc: create %s through %s: %s\n", c, node, a.text())
		return 0
	}
	appendLine(filepath.Join(stateDir, "created"), c)
	console(fmt.Sprintf("wvc: created collection %s through %s", c, node))
	event("wv.collection_created")
	return 0
}

// newCustomer adds the per-customer shard u<cmd> to the collection MT, which has Weaviate's
// multi-tenancy on (an operator's action: one shard per customer).
func newCustomer() int {
	if envDef("WVC_CREATES", "yes") != "yes" {
		return 0
	}
	r := rng()
	t := fmt.Sprintf("u%d", cmdID())
	node := nodes[r.IntN(len(nodes))]
	body, _ := json.Marshal([]any{map[string]any{"name": t}})
	a := call(node, "POST", "/v1/schema/MT/tenants", body, 30*time.Second)
	if a.err != nil || a.status != 200 {
		fmt.Fprintf(os.Stderr, "wvc: add shard %s of MT through %s: %s\n", t, node, a.text())
		return 0
	}
	appendLine(filepath.Join(stateDir, "created"), "MT "+t)
	console(fmt.Sprintf("wvc: added shard %s of MT through %s", t, node))
	event("wv.customer_added")
	if envDef("WVC_FILL", "no") == "yes" {
		// one object into the new shard at QUORUM right away, as an import that follows
		id := fmt.Sprintf("00000000-0000-4000-a000-%012x", cmdID())
		ob, _ := json.Marshal(map[string]any{"class": "MT", "id": id, "tenant": t, "properties": map[string]any{"n": t}, "vector": vec(r)})
		b := call(node, "POST", "/v1/objects?consistency_level=QUORUM", ob, 30*time.Second)
		console(fmt.Sprintf("wvc: wrote one object into shard %s of MT: %s", t, b.text()))
		if b.err == nil && b.status == 200 {
			event("wv.customer_filled")
		}
	}
	return 0
}

// read logs every node's own copy of a few keys during the run, for the timeline only.
func read() int {
	r := rng()
	ents, _ := os.ReadDir(filepath.Join(stateDir, "keys"))
	if len(ents) == 0 {
		return 0
	}
	k := ents[r.IntN(len(ents))].Name()
	var parts []string
	for _, n := range nodes {
		v, ok, _ := getOne(n, k, "", n)
		if !ok {
			v = "?"
		}
		parts = append(parts, n+"="+v)
	}
	console(fmt.Sprintf("wvc: read %s %s", k, strings.Join(parts, " ")))
	return 0
}

// ---- replication factor changes (an operator's action, WVC_SCALE=yes) ----

func factorOf(c string) int {
	for _, n := range nodes {
		a := call(n, "GET", "/v1/schema/"+c, nil, 10*time.Second)
		if a.err != nil || a.status != 200 {
			continue
		}
		var d struct {
			ReplicationConfig struct {
				Factor int `json:"factor"`
			} `json:"replicationConfig"`
		}
		if json.Unmarshal(a.body, &d) == nil && d.ReplicationConfig.Factor > 0 {
			return d.ReplicationConfig.Factor
		}
	}
	return 0
}

// scaleTo asks Weaviate for the plan that brings Item's replication factor to f, and applies it.
func scaleTo(node string, f int) (string, bool) {
	a := call(node, "GET", fmt.Sprintf("/v1/replication/scale?collection=%s&replicationFactor=%d", class, f), nil, 30*time.Second)
	if a.err != nil || a.status != 200 {
		return "plan: " + a.text(), false
	}
	b := call(node, "POST", "/v1/replication/scale", a.body, 30*time.Second)
	if b.err != nil || b.status/100 != 2 {
		return "apply: " + b.text(), false
	}
	return b.text(), true
}

// scale changes Item's replication factor between 2 and 3: 3 to 2 removes a replica of each
// shard, 2 to 3 copies one back.
func scale() int {
	if envDef("WVC_SCALE", "no") != "yes" {
		return 0
	}
	r := rng()
	node := nodes[r.IntN(len(nodes))]
	f := factorOf(class)
	if f == 0 {
		return 0
	}
	to := 2
	if f == 2 {
		to = 3
	}
	why, ok := scaleTo(node, to)
	console(fmt.Sprintf("wvc: scale Item from %d to %d through %s: %v %s", f, to, node, ok, why))
	if ok {
		event("wv.scaled")
	}
	return 0
}

// move moves one replica of one of Item's shards to the node that has none (an operator's
// action, WVC_MOVE=yes, with a replication factor of 2).
func move() int {
	if envDef("WVC_MOVE", "no") != "yes" {
		return 0
	}
	r := rng()
	node := nodes[r.IntN(len(nodes))]
	a := call(node, "GET", "/v1/replication/sharding-state?collection="+class, nil, 15*time.Second)
	if a.err != nil || a.status != 200 {
		console("wvc: move: sharding state through " + node + ": " + a.text())
		return 0
	}
	var d struct {
		ShardingState struct {
			Shards []struct {
				Shard    string   `json:"shard"`
				Replicas []string `json:"replicas"`
			} `json:"shards"`
		} `json:"shardingState"`
	}
	if json.Unmarshal(a.body, &d) != nil || len(d.ShardingState.Shards) == 0 {
		console("wvc: move: no shards in " + a.text())
		return 0
	}
	sh := d.ShardingState.Shards[r.IntN(len(d.ShardingState.Shards))]
	has := map[string]bool{}
	for _, x := range sh.Replicas {
		has[x] = true
	}
	var free []string
	for _, n := range nodes {
		if !has[n] {
			free = append(free, n)
		}
	}
	if len(free) == 0 || len(sh.Replicas) == 0 {
		return 0
	}
	src := sh.Replicas[r.IntN(len(sh.Replicas))]
	tgt := free[r.IntN(len(free))]
	body, _ := json.Marshal(map[string]any{"collection": class, "shard": sh.Shard, "sourceNode": src, "targetNode": tgt, "type": "MOVE"})
	b := call(node, "POST", "/v1/replication/replicate", body, 30*time.Second)
	console(fmt.Sprintf("wvc: move shard %s from %s to %s through %s: %s", sh.Shard, src, tgt, node, b.text()))
	if b.err == nil && b.status == 200 {
		event("wv.move_started")
	}
	return 0
}

// opsDone waits until every replication operation of Item is READY or CANCELLED.
func opsDone(until time.Time) (bool, string) {
	last := ""
	for {
		a := call(nodes[0], "GET", "/v1/replication/replicate/list?collection="+class, nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			var ops []struct {
				ID     string `json:"id"`
				Shard  string `json:"shard"`
				Target string `json:"targetNode"`
				Type   string `json:"type"`
				Status struct {
					State string `json:"state"`
				} `json:"status"`
			}
			if json.Unmarshal(a.body, &ops) == nil {
				open := 0
				last = ""
				for _, o := range ops {
					if o.Status.State != "READY" && o.Status.State != "CANCELLED" {
						open++
						last = fmt.Sprintf("%s of shard %s to %s is %s", o.Type, o.Shard, o.Target, o.Status.State)
					}
				}
				if open == 0 {
					return true, ""
				}
			}
		} else {
			last = a.text()
		}
		if time.Now().After(until) {
			return false, last
		}
		time.Sleep(3 * time.Second)
	}
}

// ---- setup ----

// cmdReady passes when the node answers /v1/.well-known/live, or when its gossip port accepts
// a connection: a node that restarts while a partition cuts it off from w1 binds the gossip
// port at once and then waits to join (up to RAFT_BOOTSTRAP_TIMEOUT) before it serves the API.
// hydo waits for the readiness of a restarted node before the step at which the partition
// ends, so a check of the API alone would wait for a partition that hydo never ends.
func cmdReady(addr string) int {
	a := call(addr, "GET", "/v1/.well-known/live", nil, 4*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	c, err := net.DialTimeout("tcp", addr+":7100", 2*time.Second)
	if err == nil {
		c.Close()
		return 0
	}
	return 1
}

// shardsLoaded is true when every node's /v1/nodes?output=verbose lists a shard of each class.
func shardsLoaded(classes []string) bool {
	for _, n := range nodes {
		a := call(n, "GET", "/v1/nodes?output=verbose", nil, 10*time.Second)
		if a.err != nil || a.status != 200 {
			return false
		}
		var d struct {
			Nodes []struct {
				Name   string `json:"name"`
				Shards []struct {
					Class string `json:"class"`
				} `json:"shards"`
			} `json:"nodes"`
		}
		if json.Unmarshal(a.body, &d) != nil || len(d.Nodes) != 3 {
			return false
		}
		for _, x := range d.Nodes {
			has := map[string]bool{}
			for _, sh := range x.Shards {
				has[sh.Class] = true
			}
			for _, c := range classes {
				if !has[c] {
					return false
				}
			}
		}
	}
	return true
}

func cmdInit() int {
	if !waitHealthy(time.Now().Add(170 * time.Second)) {
		fmt.Println("the three nodes were not HEALTHY within 170 s")
		return 1
	}
	rf := atoiDef(envDef("WVC_FACTOR", "3"), 3)
	async := envDef("WVC_ASYNC", "yes") == "yes"
	for _, c := range []string{class, "Probe"} {
		props := []any{map[string]any{"name": "k", "dataType": []string{"text"}}, map[string]any{"name": "v", "dataType": []string{"text"}}}
		if c == "Probe" {
			props = []any{map[string]any{"name": "n", "dataType": []string{"text"}}}
		}
		rc := map[string]any{"factor": rf, "asyncEnabled": async}
		if ds := os.Getenv("WVC_DELETION"); ds != "" {
			rc["deletionStrategy"] = ds
		}
		body, _ := json.Marshal(map[string]any{"class": c, "vectorizer": "none", "replicationConfig": rc, "properties": props})
		a := call("w1", "POST", "/v1/schema", body, 30*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Printf("create %s: %s\n", c, a.text())
			return 1
		}
	}
	if a := call("w1", "POST", "/v1/schema", classBody("MT", rf, async, true), 30*time.Second); a.err != nil || a.status != 200 {
		fmt.Printf("create MT: %s\n", a.text())
		return 1
	}
	// every node knows the collections
	until := time.Now().Add(60 * time.Second)
	for _, n := range nodes {
		for {
			a := call(n, "GET", "/v1/schema/Probe", nil, 5*time.Second)
			if a.err == nil && a.status == 200 {
				break
			}
			if time.Now().After(until) {
				fmt.Printf("%s does not know the collections: %s\n", n, a.text())
				return 1
			}
			time.Sleep(time.Second)
		}
	}
	// every node has created the shards, so that the sync at the end of provisioning holds them
	for !shardsLoaded([]string{class, "Probe"}) {
		if time.Now().After(until.Add(60 * time.Second)) {
			fmt.Println("not every node lists the shards of Item and Probe")
			return 1
		}
		time.Sleep(time.Second)
	}
	time.Sleep(3 * time.Second)
	fmt.Println("three nodes HEALTHY; collections Item and Probe with replication factor", rf)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: wvc ready|init|op|read|readback|check|raw ...")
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
	case "readback":
		rc = readBack()
	case "collection":
		rc = newCollection()
	case "customer":
		rc = newCustomer()
	case "scale":
		rc = scale()
	case "move":
		rc = move()
	case "seq":
		rc = seq()
	case "check":
		switch os.Args[2] {
		case "converge":
			rc = checkConverge()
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
