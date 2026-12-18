// mbc is the test client of the Metabase example: the workload's dashboards and public links
// through Metabase's HTTP API, the read-back and the checks.
//
//	mbc ready               Metabase answers GET /api/health with {"status":"ok"}
//	mbc init                the first user (POST /api/setup), the collection hydo and the shared
//	                        dashboards s0 to s29
//	mbc op save             one dashboard of the command: its create, one or two edits, and in
//	                        one command of four a delete
//	mbc op share            two clients at once ask for the public link of one shared dashboard
//	                        (POST /api/dashboard/<id>/public_link)
//	mbc readback            the final: of the messages check: each dashboard write's effect
//	mbc check shares        every public link that Metabase handed out opens its dashboard, and
//	                        each dashboard has one link
//	mbc check serves        Metabase saves a new dashboard and shows it
//
// Metabase listens on 10.89.0.11:3000; its application database is PostgreSQL. The client logs in
// as the first user, whom init makes, and keeps the session in /data/mbc/session.
//
// Keys and values. A dashboard is the register d<n> (n is the command that made it), named
// hydo-d<n>-<seed> in the collection hydo. Its value is its description v<k>: k is the seq of the
// write that set it. The history w (a messages check) has one id per write,
// <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/dashboard (value v1)
//	edit    e  PUT /api/dashboard/<id> with the description only (value v<seq>)
//	delete  x  DELETE /api/dashboard/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The public links have their own journal (shares).
package main

import (
	"bytes"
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
	keyDir = "/data/mbc"
	email  = "hydo@example.com"
	pass   = "hydo-Metabase-1" // the first user's password, set by init
	prog   = "mbc"
	shared = 30 // the shared dashboards s0 to s29
	// the prefix of the events of a reaction (A=mb.save_acked+<ms>:cut)
	eventPrefix = "mb"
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

// seed is the run's seed. init keeps it in /data/mbc/seed: the read-back, a final command, may run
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
// (A=mb.save_acked+<ms>:cut, hydo explore --reactive-at mb.save_acked@20).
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




// session is the session id that init or the last login stored; login makes a new one.
func session() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "session"))
	return strings.TrimSpace(string(b))
}

func login() bool {
	a := do("POST", "/api/session", map[string]string{"Content-Type": "application/json"},
		jsonBody(map[string]any{"username": email, "password": pass}), 60*time.Second)
	id := str(a.obj(), "id")
	if a.err != nil || a.status != 200 || id == "" {
		fmt.Fprintln(os.Stderr, "mbc: login:", a.err, a.text())
		return false
	}
	appendSynced(filepath.Join(keyDir, "session.new"), id)
	os.Rename(filepath.Join(keyDir, "session.new"), filepath.Join(keyDir, "session"))
	return true
}

// call sends one request with the session; on 401 it logs in once and sends it again (a request
// that got 401 did nothing).
func call(method, path string, body any, timeout time.Duration) answer {
	var b []byte
	if body != nil {
		b = jsonBody(body)
	}
	send := func() answer {
		h := map[string]string{"X-Metabase-Session": session()}
		if body != nil {
			h["Content-Type"] = "application/json"
		}
		return do(method, path, h, b, timeout)
	}
	a := send()
	if a.err == nil && a.status == 401 && login() {
		a = send()
	}
	return a
}

func name(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

func collectionID() int { return atoiDef(strings.Join(readLines(filepath.Join(keyDir, "collection")), ""), 0) }

func num(m map[string]any, k string) int {
	if f, ok := m[k].(float64); ok {
		return int(f)
	}
	return 0
}

// sharedIDs: the ids of the shared dashboards s0 to s29, from init's file.
func sharedIDs() []int {
	var out []int
	for _, l := range readLines(filepath.Join(keyDir, "shared")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out = append(out, atoiDef(f[1], 0))
		}
	}
	return out
}

// dashIDs: key -> the id that the create's answer named, from the client's journal.
func dashIDs() map[string]int {
	out := map[string]int{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = atoiDef(f[1], 0)
		}
	}
	return out
}

// dashboard reads a dashboard: its description, whether it is archived, and its public uuid;
// status 404 when Metabase has none.
func dashboard(id int) (map[string]any, answer) {
	a := call("GET", "/api/dashboard/"+strconv.Itoa(id), nil, 60*time.Second)
	if a.status != 200 || a.err != nil {
		return nil, a
	}
	m := a.obj()
	if m == nil {
		return nil, answer{status: a.status, body: a.body, err: fmt.Errorf("no JSON object")}
	}
	return m, a
}

// ---- init ----

func ready() int {
	a := do("GET", "/api/health", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 && strings.Contains(string(a.body), `"ok"`) {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("mbc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	// the first user: the setup token from the public properties, then POST /api/setup
	if session() == "" || !login() {
		p := do("GET", "/api/session/properties", nil, nil, 60*time.Second)
		tok := str(p.obj(), "setup-token")
		if p.err != nil || p.status != 200 || tok == "" {
			fmt.Println("mbc: init: no setup token:", p.err, p.text())
			return 1
		}
		a := do("POST", "/api/setup", map[string]string{"Content-Type": "application/json"}, jsonBody(map[string]any{
			"token": tok,
			"user":  map[string]any{"email": email, "password": pass, "first_name": "hydo", "last_name": "test"},
			"prefs": map[string]any{"site_name": "hydo"},
		}), 120*time.Second)
		id := str(a.obj(), "id")
		if a.err != nil || a.status != 200 || id == "" {
			fmt.Println("mbc: init: setup:", a.err, a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "session"), id)
	}
	if collectionID() == 0 {
		a := call("POST", "/api/collection", map[string]any{"name": "hydo"}, 60*time.Second)
		if a.err != nil || a.status != 200 || num(a.obj(), "id") == 0 {
			fmt.Println("mbc: init: collection:", a.err, a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "collection"), strconv.Itoa(num(a.obj(), "id")))
	}
	for i := len(sharedIDs()); i < shared; i++ {
		a := call("POST", "/api/dashboard", map[string]any{"name": name("s" + strconv.Itoa(i)), "collection_id": collectionID()}, 60*time.Second)
		if a.err != nil || a.status != 200 || num(a.obj(), "id") == 0 {
			fmt.Println("mbc: init: shared dashboard:", a.err, a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "shared"), fmt.Sprintf("s%d %d", i, num(a.obj(), "id")))
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("mbc: init: the first user, the collection", collectionID(), "and", shared, "shared dashboards")
	return 0
}

// ---- the workload ----

// serial: with the file /etc/mbc-serial (the contrast's root), the two clients of a share command
// run one after the other instead of at once.
func serial() bool {
	_, err := os.Stat("/etc/mbc-serial")
	return err == nil
}

// opSave: the command's dashboard. The create, then one or two edits of its description, and in
// one command of four a delete. A write whose outcome is not certain ends the command.
func opSave() int {
	r := rng()
	key := "d" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/api/dashboard", map[string]any{"name": name(key), "description": "v1", "collection_id": collectionID()}, 60*time.Second)
	oc, why := outcome(a)
	id := num(a.obj(), "id")
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), fmt.Sprintf("%s %d", key, id))
	}
	finish(o, oc, strconv.Itoa(id), why)
	if oc != "ack" || id == 0 {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := call("PUT", "/api/dashboard/"+strconv.Itoa(id), map[string]any{"description": o.val}, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, strconv.Itoa(id), why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", "/api/dashboard/"+strconv.Itoa(id), nil, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, strconv.Itoa(id), why)
	}
	return 0
}

// opShare: two clients at once ask for the public link of the shared dashboard s<k>, k = (the
// command's id / 2) mod 30, so that two commands in a row also meet on one dashboard. Metabase
// promises one link per dashboard: "If this Dashboard has already been shared, it will return
// the existing public link rather than creating a new one." Each answer goes to the journal
// shares: "<id> <outcome> s<k> <dashboard id> <uuid>".
func opShare() int {
	ids := sharedIDs()
	if len(ids) < shared {
		fmt.Fprintln(os.Stderr, "mbc: share: init made", len(ids), "shared dashboards")
		return 0
	}
	k := (cmdID() / 2) % shared
	dash := ids[k]
	var wg sync.WaitGroup
	for c := 0; c < 2; c++ {
		wg.Add(1)
		go func(c int) {
			defer wg.Done()
			id := fmt.Sprintf("share.%d.%d", cmdID(), c)
			hrec("l", cmdID()*2+c, "invoke", "share", "l", id)
			a := call("POST", fmt.Sprintf("/api/dashboard/%d/public_link", dash), nil, 60*time.Second)
			oc, why := outcome(a)
			u := str(a.obj(), "uuid")
			if oc == "ack" && u == "" {
				oc, why = "unknown", "no uuid: "+a.text()
			}
			if u == "" {
				u = "-"
			}
			appendSynced(filepath.Join(keyDir, "shares"), fmt.Sprintf("%s %s s%d %d %s", id, oc, k, dash, u))
			hrec("l", cmdID()*2+c, map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "share", "l", id)
			if oc == "ack" {
				event(eventPrefix + ".share_acked")
			} else {
				fmt.Fprintf(os.Stderr, "mbc: %s: %s: %s\n", id, oc, why)
			}
		}(c)
		if serial() {
			wg.Wait()
		}
	}
	wg.Wait()
	return 0
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := call("GET", fmt.Sprintf("/api/collection/%d", collectionID()), nil, 20*time.Second)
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

// names lists the dashboards of the collection hydo by name: key -> how many hold the name.
func names() (map[string]int, error) {
	a := call("GET", fmt.Sprintf("/api/collection/%d/items?models=dashboard", collectionID()), nil, 60*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, fmt.Errorf("GET the collection's items: %v %s", a.err, a.text())
	}
	var r struct {
		Data []struct {
			Name string `json:"name"`
		} `json:"data"`
	}
	if err := json.Unmarshal(a.body, &r); err != nil {
		return nil, err
	}
	out := map[string]int{}
	suffix := fmt.Sprintf("-%d", seed())
	for _, d := range r.Data {
		if strings.HasPrefix(d.Name, "hydo-d") && strings.HasSuffix(d.Name, suffix) {
			out[strings.TrimSuffix(strings.TrimPrefix(d.Name, "hydo-"), suffix)]++
		}
	}
	return out, nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Metabase did not answer within 300 s of the heal")
		return 0
	}
	by, _ := opsByKey()
	ids := dashIDs()
	listed, err := names()
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	vals := map[string]string{}
	for k := range by {
		id, ok := ids[k]
		if !ok {
			// no acknowledged create: the collection's list says whether one exists
			if listed[k] > 0 {
				vals[k] = "v1"
			} else {
				vals[k] = "x"
			}
			continue
		}
		m, a := dashboard(id)
		switch {
		case a.err == nil && a.status == 404:
			vals[k] = "x"
		case a.err != nil || a.status != 200:
			fmt.Println("no read-back: GET dashboard", id, a.err, a.text())
			return 0
		case m["archived"] == true:
			vals[k] = "x"
		default:
			vals[k] = str(m, "description")
		}
	}
	judge(func(k string) (string, int) {
		if vals[k] == "x" {
			return "x", listed[k]
		}
		return vals[k], max(1, listed[k])
	})
	return 0
}

// ---- the checks ----

// checkShares: every public link that Metabase acknowledged opens its dashboard
// (GET /api/public/dashboard/<uuid> answers 200), and every acknowledged answer for one
// dashboard named the same link, the one the dashboard holds.
func checkShares() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("mbc: check shares: Metabase did not answer within 300 s of the heal")
		return 1
	}
	type ans struct{ id, uuid string }
	acked := map[int][]ans{}
	label := map[int]string{}
	n := 0
	for _, l := range readLines(filepath.Join(keyDir, "shares")) {
		f := strings.Fields(l)
		if len(f) != 5 || f[1] != "ack" {
			continue
		}
		d := atoiDef(f[3], 0)
		acked[d] = append(acked[d], ans{f[0], f[4]})
		label[d] = f[2]
		n++
	}
	var dashes []int
	for d := range acked {
		dashes = append(dashes, d)
	}
	sort.Ints(dashes)
	bad := 0
	for _, d := range dashes {
		m, a := dashboard(d)
		if a.err != nil || a.status != 200 {
			fmt.Println("mbc: check shares: GET dashboard", d, a.err, a.text())
			return 1
		}
		stored := str(m, "public_uuid")
		links := map[string][]string{}
		for _, x := range acked[d] {
			links[x.uuid] = append(links[x.uuid], x.id)
		}
		if len(links) > 1 {
			bad++
			var parts []string
			for u, xs := range links {
				parts = append(parts, fmt.Sprintf("%s for %s", u, strings.Join(xs, " ")))
			}
			sort.Strings(parts)
			fmt.Printf("mbc: check shares: %s (dashboard %d) got %d different public links: %s; it holds %s\n",
				label[d], d, len(links), strings.Join(parts, "; "), stored)
		}
		for u, xs := range links {
			p := do("GET", "/api/public/dashboard/"+u, nil, nil, 60*time.Second)
			if p.err != nil || p.status != 200 {
				bad++
				fmt.Printf("mbc: check shares: the public link %s of %s, acknowledged to %s, answers %v %s\n",
					u, label[d], strings.Join(xs, " "), p.err, p.text())
			}
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("mbc: check shares: %d acknowledged links of %d dashboards open\n", n, len(dashes))
	return 0
}

func checkServes() int {
	a := call("POST", "/api/dashboard", map[string]any{"name": fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000), "collection_id": collectionID()}, 60*time.Second)
	id := num(a.obj(), "id")
	if a.err != nil || a.status != 200 || id == 0 {
		fmt.Println("mbc: check serves: create:", a.err, a.text())
		return 1
	}
	if _, g := dashboard(id); g.err != nil || g.status != 200 {
		fmt.Println("mbc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/dashboard/"+strconv.Itoa(id), nil, 30*time.Second)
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
	case "op share":
		rc = opShare()
	case "readback ":
		rc = readBack()
	case "check shares":
		rc = checkShares()
	case "check serves":
		rc = checkServes()
	default:
		fmt.Fprintln(os.Stderr, "usage: mbc ready|init|op save|op share|readback|check shares|check serves")
		rc = 2
	}
	os.Exit(rc)
}
