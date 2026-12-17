// gfc is the test client of the Grafana example: the workload's dashboards through Grafana's
// HTTP API, the read-back and the checks.
//
//	gfc ready               Grafana answers GET /api/health with the database ok
//	gfc init                the folder hydo and the shared dashboard, as the user admin
//	gfc op save             one dashboard of the command: its create, one or two edits, and in
//	                        one command of four a delete
//	gfc op bump             one edit of the shared dashboard: read it, add one to its counter, and
//	                        save it with the version that was read (overwrite false)
//	gfc readback            the final: of the messages check: each dashboard write's effect
//	gfc check bumps         the shared dashboard's counter counts every acknowledged edit, and
//	                        no two acknowledged edits started from the same version
//	gfc check versions      each dashboard's version history holds its versions once each
//	gfc check serves        Grafana saves a new dashboard and shows it
//
// Grafana listens on 10.89.0.11:3000. The client chooses each dashboard's uid, so a second try of
// a create is refused (412) and never makes a second dashboard.
//
// Keys and values. A dashboard is the register d<n> (n is the command that made it), uid
// h<seed>d<n>, title hydo-d<n>-<seed>. Its value is its description v<k>: k is the seq of the
// write that set it. The history w (a messages check) has one id per write,
// <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/dashboards/db without a version (value v1)
//	edit    e  POST /api/dashboards/db with the version just read (value v<seq>)
//	delete  x  DELETE /api/dashboards/uid/<uid> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The edits of the shared dashboard have their own journal (bumps).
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
	"syscall"
	"time"
)

const (
	base   = "http://10.89.0.11:3000"
	keyDir = "/data/gfc"
	user   = "admin"
	pass   = "admin" // Grafana's default administrator
	prog   = "gfc"
	folder = "hydo"
	// the prefix of the events of a reaction (A=gf.save_acked+<ms>:cut)
	eventPrefix = "gf"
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

// seed is the run's seed. init keeps it in /data/gfc/seed: the read-back, a final command, may run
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
// (A=gt.save_acked+<ms>:cut, hydo explore --reactive-at gt.save_acked@20).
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

// ---- the API ----

func call(method, path string, body any, timeout time.Duration) answer {
	h := map[string]string{"Authorization": "Basic " + base64.StdEncoding.EncodeToString([]byte(user+":"+pass))}
	var b []byte
	if body != nil {
		b = jsonBody(body)
		h["Content-Type"] = "application/json"
	}
	return do(method, path, h, b, timeout)
}

func uid(key string) string { return fmt.Sprintf("h%d%s", seed(), key) }

func title(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

// dashboard is the JSON of a dashboard of the run: one text panel, and the value in its
// description.
func dashboard(key, val string, version int) map[string]any {
	d := map[string]any{
		"uid":           uid(key),
		"title":         title(key),
		"description":   val,
		"schemaVersion": 41,
		"panels": []any{map[string]any{
			"id": 1, "type": "text", "title": "hydo",
			"gridPos": map[string]any{"h": 4, "w": 12, "x": 0, "y": 0},
			"options": map[string]any{"mode": "markdown", "content": val},
		}},
	}
	if version > 0 {
		d["version"] = version
	}
	return d
}

func save(key, val string, version int) answer {
	return call("POST", "/api/dashboards/db", map[string]any{
		"dashboard": dashboard(key, val, version), "folderUid": folder, "overwrite": false, "message": val,
	}, 30*time.Second)
}

// current reads a dashboard: its description and version; status 404 when Grafana has none.
func current(key string) (string, int, answer) {
	a := call("GET", "/api/dashboards/uid/"+uid(key), nil, 30*time.Second)
	if a.status != 200 {
		return "", 0, a
	}
	var r struct {
		Dashboard struct {
			Description string  `json:"description"`
			Version     float64 `json:"version"`
		} `json:"dashboard"`
	}
	if err := json.Unmarshal(a.body, &r); err != nil {
		return "", 0, answer{status: a.status, body: a.body, err: err}
	}
	return r.Dashboard.Description, int(r.Dashboard.Version), a
}

// ---- init ----

func ready() int {
	a := do("GET", "/api/health", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 && strings.Contains(string(a.body), `"database": "ok"`) {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("gfc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	a := call("POST", "/api/folders", map[string]any{"uid": folder, "title": "hydo"}, 60*time.Second)
	if a.err != nil || (a.status != 200 && a.status != 409 && a.status != 412) {
		fmt.Println("gfc: init: folder:", a.err, a.text())
		return 1
	}
	a = save("shared", "n0", 0)
	if a.err != nil || a.status != 200 {
		fmt.Println("gfc: init: the shared dashboard:", a.err, a.text())
		return 1
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("gfc: init: the folder hydo and the shared dashboard", uid("shared"))
	return 0
}

// ---- the workload ----

// opSave: the command's dashboard. The create, then one or two edits, each with the version just
// read, and in one command of four a delete. A write whose outcome is not certain ends the
// command.
func opSave() int {
	r := rng()
	key := "d" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := save(key, "v1", 0)
	oc, why := outcome(a)
	finish(o, oc, uid(key), why)
	if oc != "ack" {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		_, ver, g := current(key)
		if g.err != nil || g.status != 200 {
			fmt.Fprintln(os.Stderr, "gfc: read before an edit:", g.err, g.text())
			return 0
		}
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := save(key, o.val, ver)
		oc, why := outcome(a)
		finish(o, oc, uid(key), why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", "/api/dashboards/uid/"+uid(key), nil, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, uid(key), why)
	}
	return 0
}

// opBump: read the shared dashboard, add one to its counter n<c>, and save it with the version
// that was read. A concurrent edit between the read and the save must make Grafana refuse it
// (412 version-mismatch). The journal keeps the version that each edit started from.
func opBump() int {
	val, ver, g := current("shared")
	if g.err != nil || g.status != 200 {
		fmt.Fprintln(os.Stderr, "gfc: bump: read:", g.err, g.text())
		return 0
	}
	c := atoiDef(strings.TrimPrefix(val, "n"), -1)
	if c < 0 {
		fmt.Fprintln(os.Stderr, "gfc: bump: the counter is", val)
		return 0
	}
	id := fmt.Sprintf("bump.%d", cmdID())
	hrec("c", cmdID(), "invoke", "bump", "c", id)
	a := save("shared", "n"+strconv.Itoa(c+1), ver)
	oc, why := outcome(a)
	nv := 0
	if oc == "ack" {
		if v, ok := a.obj()["version"].(float64); ok {
			nv = int(v)
		}
	}
	appendSynced(filepath.Join(keyDir, "bumps"), fmt.Sprintf("%s %s %d %d", id, oc, ver, nv))
	hrec("c", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "bump", "c", id)
	if oc == "ack" {
		event(eventPrefix + ".bump_acked")
	} else {
		fmt.Fprintf(os.Stderr, "gfc: %s: %s: %s\n", id, oc, why)
	}
	return 0
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := call("GET", "/api/folders/"+folder, nil, 10*time.Second)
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

// search lists the dashboards of the run by title: key -> how many hold the title.
func search() (map[string]int, error) {
	a := call("GET", "/api/search?type=dash-db&limit=5000&query="+fmt.Sprintf("hydo-d"), nil, 60*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, fmt.Errorf("GET /api/search: %v %s", a.err, a.text())
	}
	var hits []struct {
		Title string `json:"title"`
	}
	if err := json.Unmarshal(a.body, &hits); err != nil {
		return nil, err
	}
	out := map[string]int{}
	suffix := fmt.Sprintf("-%d", seed())
	for _, h := range hits {
		if strings.HasPrefix(h.Title, "hydo-d") && strings.HasSuffix(h.Title, suffix) {
			out[strings.TrimSuffix(strings.TrimPrefix(h.Title, "hydo-"), suffix)]++
		}
	}
	return out, nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Grafana did not answer within 300 s of the heal")
		return 0
	}
	by, _ := opsByKey()
	titles, err := search()
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	vals := map[string]string{}
	for k := range by {
		v, _, a := current(k)
		switch {
		case a.err == nil && a.status == 404:
			vals[k] = "x"
		case a.err != nil || a.status != 200:
			fmt.Println("no read-back: GET", uid(k), a.err, a.text())
			return 0
		default:
			vals[k] = v
		}
		if (vals[k] == "x") != (titles[k] == 0) {
			fmt.Printf("%s: GET by uid gives %s, the search lists it %d times\n", k, vals[k], titles[k])
		}
	}
	judge(func(k string) (string, int) {
		if vals[k] == "x" {
			return "x", 0
		}
		return vals[k], max(1, titles[k])
	})
	return 0
}

// ---- the checks ----

// checkBumps: the shared dashboard's counter equals the acknowledged edits (and at most the
// unknown ones more), and no two acknowledged edits started from the same version: each was
// saved with the version it read, so a second save from that version must be refused.
func checkBumps() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("gfc: check bumps: Grafana did not answer within 300 s of the heal")
		return 1
	}
	val, ver, a := current("shared")
	if a.err != nil || a.status != 200 {
		fmt.Println("gfc: check bumps: read:", a.err, a.text())
		return 1
	}
	got := atoiDef(strings.TrimPrefix(val, "n"), -1)
	oc := map[string]string{}
	from := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "bumps")) {
		f := strings.Fields(l)
		if len(f) != 4 {
			continue
		}
		oc[f[0]] = f[1]
		from[f[0]] = f[2]
	}
	acked, unknown, bad := 0, 0, 0
	starts := map[string][]string{}
	for id, o := range oc {
		switch o {
		case "ack":
			acked++
			starts[from[id]] = append(starts[from[id]], id)
		case "unknown":
			unknown++
		}
	}
	for v, ids := range starts {
		if len(ids) > 1 {
			sort.Strings(ids)
			bad++
			fmt.Printf("gfc: check bumps: %d acknowledged edits started from version %s: %s\n", len(ids), v, strings.Join(ids, " "))
		}
	}
	if got < acked || got > acked+unknown {
		bad++
		fmt.Printf("gfc: check bumps: the counter is %d, but %d edits were acknowledged and %d had no certain outcome\n", got, acked, unknown)
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("gfc: check bumps: the counter is %d (version %d), %d acknowledged, %d unknown\n", got, ver, acked, unknown)
	return 0
}

// checkVersions: the version history of each dashboard of the run lists each version once.
func checkVersions() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("gfc: check versions: Grafana did not answer within 300 s of the heal")
		return 1
	}
	by, _ := opsByKey()
	keys := []string{"shared"}
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	bad := 0
	for _, k := range keys {
		a := call("GET", "/api/dashboards/uid/"+uid(k)+"/versions?limit=1000", nil, 60*time.Second)
		if a.status == 404 {
			continue
		}
		if a.err != nil || a.status != 200 {
			fmt.Println("gfc: check versions:", uid(k), a.err, a.text())
			return 1
		}
		var vs []struct {
			Version float64 `json:"version"`
		}
		var wrapped struct {
			Versions []struct {
				Version float64 `json:"version"`
			} `json:"versions"`
		}
		if json.Unmarshal(a.body, &vs) != nil {
			json.Unmarshal(a.body, &wrapped)
			vs = wrapped.Versions
		}
		seen := map[int]bool{}
		for _, v := range vs {
			if seen[int(v.Version)] {
				bad++
				fmt.Printf("gfc: check versions: %s lists version %d twice\n", k, int(v.Version))
			}
			seen[int(v.Version)] = true
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("gfc: check versions: %d dashboards\n", len(keys))
	return 0
}

func checkServes() int {
	key := fmt.Sprintf("s%d", time.Now().UnixNano()%1000000)
	a := save(key, "s", 0)
	if a.err != nil || a.status != 200 {
		fmt.Println("gfc: check serves: save:", a.err, a.text())
		return 1
	}
	if _, _, g := current(key); g.err != nil || g.status != 200 {
		fmt.Println("gfc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/dashboards/uid/"+uid(key), nil, 20*time.Second)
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
	case "op bump":
		rc = opBump()
	case "readback ":
		rc = readBack()
	case "check bumps":
		rc = checkBumps()
	case "check versions":
		rc = checkVersions()
	case "check serves":
		rc = checkServes()
	default:
		fmt.Fprintln(os.Stderr, "usage: gfc ready|init|op save|op bump|readback|check bumps|check versions|check serves")
		rc = 2
	}
	os.Exit(rc)
}
