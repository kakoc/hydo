// pnc is the test client of the Plane example: the setup, the workload's writes through Plane's
// public API (/api/v1/), the read-back and the final checks.
//
//	pnc ready             the API answers (any status below 500)
//	pnc init              the user, workspace and API key (Django's shell in the api service),
//	                      then the project through the API
//	pnc op <kind>         one write of the history w; the composer's HYDO_* variables drive it
//	pnc readback          the final: of the messages check: each write's effect, read back
//	pnc check serves      Plane takes a new work item
//	pnc check activity    every acknowledged new work item has exactly one "created" activity
//	pnc check unique      no two work items (or comments of one) hold one external id
//	pnc api <METHOD> <path> [<json>]   one request (for a look by hand)
//
// Plane's API listens on 10.89.0.14:8000; the client signs in with the header X-API-Key.
//
// A work item is a register: its key is d<n>, where n is the command that created it; the key is
// its name and its external id (external_source "hydo"). Its value is its state's letter (b
// Backlog, t Todo, p In Progress, d Done, c Cancelled) while it exists, "x" when it does not. Each
// comment is a key of its own, c<cmd>, whose value names the work item; the comment's external id
// is the key. The history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create   i  POST .../issues/ with the name, a state and the external id. An answer that is not
//	            certain is sent again with the same external id, at most 3 times; a 409 that names
//	            the work item acknowledges (an earlier try made it), as Plane's API documents it
//	state    s  PATCH .../issues/<id>/ with a new state (sent again while not certain)
//	comment  c  POST .../issues/<id>/comments/ with the external id (sent again like a create)
//	delete   x  DELETE .../issues/<id>/
//	twin     i  the same create sent twice at once (an integration that receives one event twice):
//	            one 201 and one 409 make one work item. With PNC_TWIN=after (the build parameter
//	            twin=after) the second one goes after the first one's answer
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. Each request waits 10 s for its answer.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	base     = "http://10.89.0.14:8000"
	stateDir = "/tmp/pnc"
	keyDir   = "/data/pnc"
	slug     = "hydo"
	token    = "plane_api_hydo0123456789abcdef0123456789abcdef"
)

var stateNames = map[string]string{"b": "Backlog", "t": "Todo", "p": "In Progress", "d": "Done", "c": "Cancelled"}
var letters = []string{"b", "t", "p", "d", "c"}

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

func seed() uint64 { return uint64(atoiDef(os.Getenv("HYDO_SEED"), 0)) }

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

func syncDir(dir string) {
	if d, err := os.Open(dir); err == nil {
		syscall.Fsync(int(d.Fd()))
		d.Close()
	}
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
	syncDir(filepath.Dir(path))
}

func writeSynced(path string, b []byte) error {
	os.MkdirAll(filepath.Dir(path), 0o755)
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o644)
	if err != nil {
		return err
	}
	f.Write(b)
	f.Sync()
	f.Close()
	syncDir(filepath.Dir(path))
	return nil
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
// (A=pl.create_acked+<ms>:cut, hydo explore --reactive-at pl.create_acked@20).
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

func (a answer) obj() map[string]any {
	var m map[string]any
	json.Unmarshal(a.body, &m)
	return m
}

// list gives the records of an answer that is a list or a page {results: [...]}.
func (a answer) list() []map[string]any {
	var xs []map[string]any
	if json.Unmarshal(a.body, &xs) == nil {
		return xs
	}
	m := a.obj()
	if rs, ok := m["results"].([]any); ok {
		for _, r := range rs {
			if o, ok := r.(map[string]any); ok {
				xs = append(xs, o)
			}
		}
	}
	return xs
}

func str(m map[string]any, k string) string {
	s, _ := m[k].(string)
	return s
}

func num(m map[string]any, k string) string {
	if f, ok := m[k].(float64); ok {
		return strconv.Itoa(int(f))
	}
	return ""
}

var client = &http.Client{Transport: &http.Transport{DisableKeepAlives: true}}

func api(method, path string, body any, timeout time.Duration) answer {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, base+"/api/v1/"+path, rd)
	if err != nil {
		return answer{err: err}
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("X-API-Key", token)
	c := *client
	c.Timeout = timeout
	res, err := c.Do(req)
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

// ---- the project ----

// project gives the project's id and its states' ids by letter, which pnc init saved.
func project() (string, map[string]string) {
	ls := readLines(filepath.Join(keyDir, "project"))
	if len(ls) == 0 {
		return "", nil
	}
	st := map[string]string{}
	for _, l := range ls[1:] {
		if f := strings.SplitN(l, "=", 2); len(f) == 2 {
			st[f[0]] = f[1]
		}
	}
	return ls[0], st
}

func issuesPath() string {
	pid, _ := project()
	return "workspaces/" + slug + "/projects/" + pid + "/issues/"
}

// ---- the keys' state ----

// keyState is the client's view of a work item: the last write's seq and value, its id and its
// number (sequence_id).
type keyState struct {
	seq int
	val string
	id  string
	sn  string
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
	if len(f) != 4 {
		return keyState{}, false
	}
	return keyState{atoiDef(f[0], 0), f[1], f[2], f[3]}, true
}

func saveState(key string, s keyState) {
	os.MkdirAll(filepath.Join(stateDir, "keys"), 0o755)
	os.WriteFile(filepath.Join(stateDir, "keys", key),
		[]byte(fmt.Sprintf("%d %s %s %s", s.seq, s.val, s.id, s.sn)), 0o644)
}

func retire(key string) { os.Remove(filepath.Join(stateDir, "keys", key)) }

func pickKey(r *rand.Rand, ok func(keyState) bool) (string, keyState) {
	ents, _ := os.ReadDir(filepath.Join(stateDir, "keys"))
	var ks []string
	for _, e := range ents {
		ks = append(ks, e.Name())
	}
	sort.Strings(ks)
	r.Shuffle(len(ks), func(i, j int) { ks[i], ks[j] = ks[j], ks[i] })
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

func live(s keyState) bool { return s.val != "x" }

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("iscx", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", o.id())
}

// finish records the outcome; on an acknowledgement it saves the key's new state, on a failure
// the state before, and an unknown outcome retires the key.
func finish(o op, oc, why, dkey string, after, before keyState) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	switch oc {
	case "ack":
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
		if dkey != "" {
			saveState(dkey, after)
		}
	case "failed":
		if before.id != "" {
			saveState(dkey, before)
		}
	default:
		if dkey != "" {
			retire(dkey)
		}
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", o.id())
	if oc == "ack" {
		event("pl.write_acked")
		if o.kind == "i" {
			event("pl.create_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "pnc: %s: %s: %s\n", o.id(), oc, why)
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

// sendAgain sends a request until its answer is certain, at most 3 times. A 409 that names the
// record with the same external id acknowledges: an earlier try made it.
func sendAgain(name string, send func() answer) (string, string, answer) {
	var oc, why string
	var a answer
	for try := 1; try <= 3; try++ {
		a = send()
		if a.status == 409 && str(a.obj(), "id") != "" {
			return "ack", "", a
		}
		oc, why = outcome(a)
		if oc != "unknown" {
			break
		}
		fmt.Fprintf(os.Stderr, "pnc: %s: try %d: %s\n", name, try, why)
		time.Sleep(2 * time.Second)
	}
	return oc, why, a
}

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	_, states := project()
	if len(states) == 0 {
		fmt.Println("pnc: no project (pnc init did not finish)")
		return 1
	}
	switch kind {
	case "create":
		k := fmt.Sprintf("d%d", c)
		lock(k)
		defer unlock(k)
		l := letters[r.IntN(len(letters))]
		o := op{"i", k, 1, l}
		begin(o)
		body := map[string]any{"name": k, "state": states[l], "external_id": k, "external_source": "hydo",
			"description_html": fmt.Sprintf("<p>work item %s</p>", k)}
		oc, why, a := sendAgain(k, func() answer { return api("POST", issuesPath(), body, 10*time.Second) })
		after := keyState{1, l, "-", "-"}
		if oc == "ack" {
			m := a.obj()
			after.id = str(m, "id")
			if a.status == 409 {
				// the 409 names the work item but not its number: read it
				m = api("GET", issuesPath()+after.id+"/", nil, 10*time.Second).obj()
			}
			after.sn = num(m, "sequence_id")
			if after.sn == "" {
				after.sn = "-"
			}
			appendSynced(filepath.Join(keyDir, "created"), fmt.Sprintf("%s %s %s %d", k, after.id, after.sn, a.status))
			if after.id == "" {
				// acknowledged without an id: no further writes
				finish(o, oc, why, "", after, keyState{})
				return 0
			}
		}
		finish(o, oc, why, k, after, keyState{})
	case "twin":
		// the same create twice at once, as an integration that receives one event twice: one
		// 201 and one 409 make one work item
		k := fmt.Sprintf("d%d", c)
		lock(k)
		defer unlock(k)
		l := letters[r.IntN(len(letters))]
		o := op{"i", k, 1, l}
		begin(o)
		body := map[string]any{"name": k, "state": states[l], "external_id": k, "external_source": "hydo",
			"description_html": fmt.Sprintf("<p>work item %s</p>", k)}
		var a1, a2 answer
		if envDef("PNC_TWIN", "both") == "after" {
			// the contrast: the second one after the first one's answer
			a1 = api("POST", issuesPath(), body, 10*time.Second)
			a2 = api("POST", issuesPath(), body, 10*time.Second)
		} else {
			as := make(chan answer, 2)
			for i := 0; i < 2; i++ {
				go func() { as <- api("POST", issuesPath(), body, 10*time.Second) }()
			}
			a1, a2 = <-as, <-as
		}
		oc, why, a := "unknown", "", a1
		for _, x := range []answer{a1, a2} {
			if x.status == 201 || (x.status == 409 && str(x.obj(), "id") != "") {
				oc, why, a = "ack", "", x
				break
			}
		}
		if oc != "ack" {
			oc, why = outcome(a1)
			if o2, w2 := outcome(a2); o2 == "unknown" {
				oc, why = o2, w2
			}
		}
		fmt.Fprintf(os.Stderr, "pnc: %s: twin answers %d and %d\n", k, a1.status, a2.status)
		after := keyState{1, l, "-", "-"}
		if oc == "ack" {
			m := a.obj()
			after.id = str(m, "id")
			if a.status == 409 {
				m = api("GET", issuesPath()+after.id+"/", nil, 10*time.Second).obj()
			}
			after.sn = num(m, "sequence_id")
			if after.sn == "" {
				after.sn = "-"
			}
			appendSynced(filepath.Join(keyDir, "created"), fmt.Sprintf("%s %s %s %d", k, after.id, after.sn, a.status))
		}
		finish(o, oc, why, k, after, keyState{})
	case "state":
		k, st := pickKey(r, live)
		if k == "" {
			return 0
		}
		defer unlock(k)
		l := letters[r.IntN(len(letters))]
		if l == st.val {
			l = letters[(indexOf(letters, l)+1+r.IntN(len(letters)-1))%len(letters)]
		}
		after := st
		after.seq++
		after.val = l
		o := op{"s", k, after.seq, l}
		begin(o)
		oc, why, _ := sendAgain(o.id(), func() answer {
			return api("PATCH", issuesPath()+st.id+"/", map[string]any{"state": states[l]}, 10*time.Second)
		})
		finish(o, oc, why, k, after, st)
	case "comment":
		k, st := pickKey(r, live)
		if k == "" {
			return 0
		}
		defer unlock(k)
		ck := fmt.Sprintf("c%d", c)
		o := op{"c", ck, 1, k}
		begin(o)
		body := map[string]any{"comment_html": fmt.Sprintf("<p>comment %s on %s</p>", ck, k), "external_id": ck, "external_source": "hydo"}
		oc, why, _ := sendAgain(o.id(), func() answer {
			return api("POST", issuesPath()+st.id+"/comments/", body, 10*time.Second)
		})
		finish(o, oc, why, "", st, keyState{})
		if oc == "unknown" {
			retire(k)
		}
	case "delete":
		k, st := pickKey(r, live)
		if k == "" {
			return 0
		}
		defer unlock(k)
		after := st
		after.seq++
		after.val = "x"
		o := op{"x", k, after.seq, "x"}
		begin(o)
		a := api("DELETE", issuesPath()+st.id+"/", nil, 10*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, k, after, st)
	default:
		return 2
	}
	return 0
}

func indexOf(xs []string, x string) int {
	for i, y := range xs {
		if y == x {
			return i
		}
	}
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

func waitServing(until time.Time) bool {
	for {
		a := api("GET", issuesPath()+"?per_page=1", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type item struct {
	id, name, ext, state, sn string
}

// listItems lists every work item of the project (Plane's cursor pages of 100).
func listItems() ([]item, bool) {
	var out []item
	cursor := "100:0:0"
	for page := 0; page < 100; page++ {
		a := api("GET", issuesPath()+"?per_page=100&cursor="+cursor, nil, 30*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("list:", a.text())
			return nil, false
		}
		for _, m := range a.list() {
			out = append(out, item{str(m, "id"), str(m, "name"), str(m, "external_id"), str(m, "state"), num(m, "sequence_id")})
		}
		m := a.obj()
		if more, _ := m["next_page_results"].(bool); !more {
			return out, true
		}
		cursor = str(m, "next_cursor")
		if cursor == "" {
			return out, true
		}
	}
	return out, true
}

// commentsOf counts the comments of a work item by their external id.
func commentsOf(id string) (map[string]int, bool) {
	a := api("GET", issuesPath()+id+"/comments/?per_page=100", nil, 30*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, false
	}
	n := map[string]int{}
	for _, m := range a.list() {
		n[str(m, "external_id")]++
	}
	return n, true
}

func readBack() int {
	proc := 900
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Plane did not answer the list of work items within 300 s of the heal")
		return 0
	}
	_, states := project()
	letterOf := map[string]string{}
	for l, id := range states {
		letterOf[id] = l
	}
	items, ok := listItems()
	if !ok {
		fmt.Println("no read-back: the list of work items did not answer")
		return 0
	}
	byExt := map[string][]item{}
	bySn := map[string][]string{}
	for _, it := range items {
		byExt[it.ext] = append(byExt[it.ext], it)
		bySn[it.sn] = append(bySn[it.sn], it.ext)
	}
	answered := map[string]string{}   // d<n> -> the number its create was answered with
	for _, l := range readLines(filepath.Join(keyDir, "created")) {
		if f := strings.Fields(l); len(f) >= 3 {
			answered[f[0]] = f[2]
		}
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	odd := 0
	say := func(f string, a ...any) {
		if odd++; odd <= 15 {
			fmt.Printf(f+"\n", a...)
		}
	}
	var ids, items2 []string
	judge := func(k string, ops []op, v, none string) {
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
			cand[none] = true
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
				if i == lastAck && v != "" {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the work item is "+v)
					}
				}
			case "failed":
				it += ";s=fail;e=refused"
			default:
				it += ";s=info"
			}
			ids, items2 = append(ids, o.id()), append(items2, it)
		}
		if v != "" && !cand[v] {
			var cs []string
			for x := range cand {
				cs = append(cs, x)
			}
			sort.Strings(cs)
			say("%s is %s, which no acknowledged or unknown write left (expected %s)", k, v, strings.Join(cs, " or "))
		}
	}
	cur := map[string]item{}
	for _, k := range keys {
		if !strings.HasPrefix(k, "d") {
			continue
		}
		its := byExt[k]
		v := ""
		switch {
		case len(its) == 0:
			v = "x"
		case len(its) > 1:
			var sns []string
			for _, it := range its {
				sns = append(sns, it.sn)
			}
			v = fmt.Sprintf("dup%d", len(its))
			say("%s: %d work items hold it (numbers %s)", k, len(its), strings.Join(sns, " "))
		case len(bySn[its[0].sn]) > 1:
			v = "numdup"
			say("%s: its number %s is also the number of %s", k, its[0].sn, strings.Join(bySn[its[0].sn], " "))
		case answered[k] != "" && answered[k] != "-" && answered[k] != its[0].sn:
			v = "num" + its[0].sn
			say("%s: its number is %s, its create was answered with %s", k, its[0].sn, answered[k])
		default:
			cur[k] = its[0]
			v = letterOf[its[0].state]
			if v == "" {
				v = "state?"
			}
		}
		judge(k, by[k], v, "x")
	}
	comments := map[string]map[string]int{}
	for _, k := range keys {
		if !strings.HasPrefix(k, "c") {
			continue
		}
		dk := by[k][0].val
		v := ""
		if it, ok := cur[dk]; ok {
			if _, seen := comments[dk]; !seen {
				comments[dk], _ = commentsOf(it.id)
			}
			if cs := comments[dk]; cs != nil {
				switch cs[k] {
				case 0:
					v = "-"
				case 1:
					v = dk
				default:
					v = fmt.Sprintf("dup%d", cs[k])
					say("%s: %d comments hold it", k, cs[k])
				}
			}
		}
		judge(k, by[k], v, "-")
	}
	// work items that no key of this run names (a second record of a key is counted above)
	for ext, its := range byExt {
		if _, ok := by[ext]; !ok && ext != "serves" {
			say("a work item no command made: external id %q, %d records", ext, len(its))
		}
	}
	for i := 0; i < len(items2); i += 20 {
		j := min(i+20, len(items2))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items2[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d keys (%d work items listed)\n", len(items2), len(keys), len(items))
	return 0
}

// ---- the checks, the setup ----

// checkServes: a work item with the external id "serves" exists or is made now.
func checkServes() int {
	body := map[string]any{"name": "serves", "external_id": "serves", "external_source": "hydo"}
	a := api("POST", issuesPath(), body, 20*time.Second)
	if a.status == 201 || (a.status == 409 && str(a.obj(), "id") != "") {
		return 0
	}
	fmt.Println("serves:", a.text())
	return 1
}

// checkUnique: no two work items of the project hold one external id, and no two comments of a
// work item. A create whose answer was not certain may have made its work item or not, but never
// two: the external id is the API's duplicate check.
func checkUnique() int {
	items, ok := listItems()
	if !ok {
		return 2
	}
	byExt := map[string][]item{}
	for _, it := range items {
		if it.ext != "" {
			byExt[it.ext] = append(byExt[it.ext], it)
		}
	}
	var exts []string
	for e := range byExt {
		exts = append(exts, e)
	}
	sort.Strings(exts)
	bad := 0
	for _, e := range exts {
		its := byExt[e]
		if len(its) > 1 {
			var sns []string
			for _, it := range its {
				sns = append(sns, it.sn)
			}
			bad++
			if bad <= 10 {
				fmt.Printf("external id %s: %d work items (numbers %s)\n", e, len(its), strings.Join(sns, " "))
			}
		}
		cs, ok := commentsOf(its[0].id)
		if !ok {
			continue
		}
		for ce, n := range cs {
			if ce != "" && n > 1 {
				bad++
				if bad <= 10 {
					fmt.Printf("comment external id %s: %d comments on %s\n", ce, n, e)
				}
			}
		}
	}
	if bad > 0 {
		fmt.Printf("%d external ids held twice\n", bad)
		return 1
	}
	return 0
}

// checkActivity: every acknowledged new work item that still exists has exactly one "created"
// activity (Plane writes it in the background, from the Celery task issue_activity).
func checkActivity() int {
	items, ok := listItems()
	if !ok {
		return 1
	}
	exists := map[string]bool{}
	for _, it := range items {
		exists[it.id] = true
	}
	bad := 0
	seen := map[string]bool{}
	for _, l := range readLines(filepath.Join(keyDir, "created")) {
		f := strings.Fields(l)
		if len(f) < 2 || f[1] == "" || seen[f[1]] || !exists[f[1]] {
			continue
		}
		seen[f[1]] = true
		a := api("GET", issuesPath()+f[1]+"/activities/?per_page=100", nil, 30*time.Second)
		if a.status != 200 {
			fmt.Println("activities:", f[0], a.text())
			return 1
		}
		n := 0
		for _, m := range a.list() {
			if str(m, "verb") == "created" && str(m, "field") == "" {
				n++
			}
		}
		if n != 1 {
			bad++
			if bad <= 10 {
				fmt.Printf("%s (%s): %d created activities\n", f[0], f[1], n)
			}
		}
	}
	if bad > 0 {
		fmt.Printf("%d work items without exactly one created activity\n", bad)
		return 1
	}
	return 0
}

func cmdReady() int {
	req, _ := http.NewRequest("GET", base+"/api/v1/users/me/", nil)
	c := *client
	c.Timeout = 4 * time.Second
	res, err := c.Do(req)
	if err != nil {
		return 1
	}
	res.Body.Close()
	if res.StatusCode < 500 {
		return 0
	}
	return 1
}

func cmdInit() int {
	deadline := time.Now().Add(600 * time.Second)
	for cmdReady() != 0 {
		if time.Now().After(deadline) {
			fmt.Println("Plane's API did not answer within 600 s")
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	// the user, the workspace and the API key, in Django's shell of the api service
	var out []byte
	var err error
	for try := 1; try <= 3; try++ {
		cmd := exec.Command("hydo-oci", "api", "/bin/sh", "-c",
			"cd /code && python manage.py shell -c \"exec(open('/etc/plane-init.py').read())\"")
		out, err = cmd.CombinedOutput()
		if err == nil && strings.Contains(string(out), "HYDO-TOKEN") {
			break
		}
		time.Sleep(3 * time.Second)
	}
	if !strings.Contains(string(out), "HYDO-TOKEN") {
		fmt.Printf("plane-init.py: %v: %s\n", err, out)
		return 1
	}
	// the project, through the API (it makes the default states and the membership)
	a := api("POST", "workspaces/"+slug+"/projects/", map[string]any{"name": "hydo", "identifier": "HY"}, 60*time.Second)
	pid := str(a.obj(), "id")
	if pid == "" {
		l := api("GET", "workspaces/"+slug+"/projects/", nil, 30*time.Second)
		for _, m := range l.list() {
			if str(m, "identifier") == "HY" {
				pid = str(m, "id")
			}
		}
	}
	if pid == "" {
		fmt.Println("project:", a.text())
		return 1
	}
	s := api("GET", "workspaces/"+slug+"/projects/"+pid+"/states/", nil, 30*time.Second)
	lines := []string{pid}
	found := 0
	for _, l := range letters {
		for _, m := range s.list() {
			if str(m, "name") == stateNames[l] {
				lines = append(lines, l+"="+str(m, "id"))
				found++
				break
			}
		}
	}
	if found != len(letters) {
		fmt.Println("states:", s.text())
		return 1
	}
	if err := writeSynced(filepath.Join(keyDir, "project"), []byte(strings.Join(lines, "\n")+"\n")); err != nil {
		fmt.Println(err)
		return 1
	}
	fmt.Println("project:", strings.Join(lines, " "))
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: pnc ready|init|op|readback|check|api ...")
		os.Exit(2)
	}
	var rc int
	switch os.Args[1] {
	case "ready":
		rc = cmdReady()
	case "init":
		rc = cmdInit()
	case "op":
		rc = runOp(os.Args[2])
	case "readback":
		rc = readBack()
	case "check":
		switch os.Args[2] {
		case "serves":
			rc = checkServes()
		case "activity":
			rc = checkActivity()
		case "unique":
			rc = checkUnique()
		default:
			rc = 2
		}
	case "api":
		var body any
		if len(os.Args) > 4 {
			json.Unmarshal([]byte(os.Args[4]), &body)
		}
		fmt.Println(api(os.Args[2], os.Args[3], body, 30*time.Second).text())
	default:
		rc = 2
	}
	os.Exit(rc)
}
