// tlc is the test client of the Trilium example: the workload's notes through Trilium's ETAPI,
// the read-back and the checks.
//
//	tlc ready               Trilium answers GET /api/health-check
//	tlc init                the new document (the first start's choice), the password, and an
//	                        ETAPI token
//	tlc op save             one note: a create, then one or two edits of its content, and a
//	                        delete in one command of four (the composer's HYDO_* variables)
//	tlc readback            the final: of the messages check: each write's effect, read back
//	tlc check tree          every note that the read-back found is a child of the root, and the
//	                        root lists no child twice
//	tlc check serves        Trilium takes a new note and shows it
//
// Trilium listens on 10.89.0.11:8080. Each note is the register c<n> (n is the command that made
// it). The client chooses the note's id (ETAPI takes noteId in create-note), so a second try of a
// create gets 409 and never makes a second note. The note's content is the version v<k>: k is the
// seq of the write that set it. The history w (a messages check) has one id per write,
// <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /etapi/create-note (value v<seq>)
//	edit    e  PUT /etapi/notes/<id>/content (value v<seq>)
//	delete  x  DELETE /etapi/notes/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes.
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	base     = "http://10.89.0.11:8080"
	stateDir = "/tmp/tlc"
	keyDir   = "/data/tlc"
	password = "hydo-trilium-password"
	prog     = "tlc"
	// the prefix of the events of a reaction (A=tl.save_acked+<ms>:cut)
	eventPrefix = "tl"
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

// seed is the run's seed. init keeps it in /data/tlc/seed: the read-back, a final command, may run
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
// (A=tl.save_acked+<ms>:cut, hydo explore --reactive-at tl.save_acked@20).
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

// noteID is the note's id: letters and digits, unique per run (the seed) and command.
func noteID(key string) string { return fmt.Sprintf("hydo%sS%d", key, seed()) }

func noteTitle(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

// the ETAPI token lives in /tmp/tlc (lost with a power cut: a new sign-in then)
func tokenFile() string { return filepath.Join(stateDir, "token") }

func login() error {
	a := do("POST", "/etapi/auth/login", map[string]string{"Content-Type": "application/json"},
		jsonBody(map[string]any{"password": password, "tokenName": "hydo"}), 30*time.Second)
	if a.err != nil || a.status/100 != 2 {
		return fmt.Errorf("etapi login: %v %s", a.err, a.text())
	}
	t := str(a.obj(), "authToken")
	if t == "" {
		return fmt.Errorf("etapi login: no authToken: %s", a.text())
	}
	os.MkdirAll(stateDir, 0o755)
	return os.WriteFile(tokenFile(), []byte(t+"\n"), 0o644)
}

// call sends one ETAPI request with the token; a 401 signs in again and sends it once more,
// because a 401 had no effect.
func call(method, path string, ctype string, body []byte, timeout time.Duration) answer {
	if len(readLines(tokenFile())) == 0 {
		if err := login(); err != nil {
			return answer{err: err}
		}
	}
	for try := 0; ; try++ {
		h := map[string]string{"Authorization": readLines(tokenFile())[0]}
		if ctype != "" {
			h["Content-Type"] = ctype
		}
		a := do(method, path, h, body, timeout)
		if a.status != 401 || try > 0 {
			return a
		}
		if err := login(); err != nil {
			return answer{err: err}
		}
	}
}

// ---- init ----

func ready() int {
	a := do("GET", "/api/health-check", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("tlc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	st := do("GET", "/api/setup/status", nil, nil, 10*time.Second)
	if !strings.Contains(string(st.body), `"isInitialized":true`) {
		a := do("POST", "/api/setup/new-document", map[string]string{"Content-Type": "application/json"}, []byte("{}"), 120*time.Second)
		if a.err != nil || a.status/100 != 2 {
			fmt.Println("tlc: init: new-document:", a.err, a.text())
			return 1
		}
		for i := 0; ; i++ {
			st = do("GET", "/api/setup/status", nil, nil, 10*time.Second)
			if strings.Contains(string(st.body), `"isInitialized":true`) {
				break
			}
			if i > 120 {
				fmt.Println("tlc: init: the document is not initialized:", st.err, st.text())
				return 1
			}
			time.Sleep(time.Second)
		}
	}
	f := url.Values{}
	f.Set("password1", password)
	f.Set("password2", password)
	a := do("POST", "/set-password", map[string]string{"Content-Type": "application/x-www-form-urlencoded"}, []byte(f.Encode()), 60*time.Second)
	if a.err != nil || a.status >= 400 {
		fmt.Println("tlc: init: set-password:", a.err, a.text())
	}
	if err := login(); err != nil {
		fmt.Println("tlc: init:", err)
		return 1
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("tlc: init: the document, the password and a token")
	return 0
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

// ---- the workload ----

// opSave: one note. The create, then one or two edits of its content, and in one command of
// four a delete. The writes of one command run in order; a write whose outcome is not certain
// ends the command.
func opSave() int {
	r := rng()
	key := "c" + strconv.Itoa(cmdID())
	id := noteID(key)
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/etapi/create-note", "application/json", jsonBody(map[string]any{
		"parentNoteId": "root", "noteId": id, "title": noteTitle(key), "type": "text", "content": "v1",
	}), 30*time.Second)
	oc, why := outcome(a)
	finish(o, oc, id, why)
	if oc != "ack" {
		return 0
	}
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		a := call("PUT", "/etapi/notes/"+id+"/content", "text/plain", []byte(o.val), 30*time.Second)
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
		a := call("DELETE", "/etapi/notes/"+id, "", nil, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
	}
	return 0
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		a := call("GET", "/etapi/app-info", "", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// stored reads one note: "x" when Trilium has no such note (or only a deleted one), else its
// content; ok is false when Trilium did not answer.
func stored(key string) (string, bool) {
	id := noteID(key)
	a := call("GET", "/etapi/notes/"+id, "", nil, 30*time.Second)
	if a.err == nil && a.status == 404 {
		return "x", true
	}
	if a.err != nil || a.status != 200 {
		return "", false
	}
	c := call("GET", "/etapi/notes/"+id+"/content", "", nil, 30*time.Second)
	if c.err != nil || c.status != 200 {
		return "", false
	}
	return strings.TrimSpace(string(c.body)), true
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Trilium did not answer within 300 s of the heal")
		return 0
	}
	by, _ := opsByKey()
	vals := map[string]string{}
	for k := range by {
		v, ok := stored(k)
		if !ok {
			fmt.Println("no read-back: Trilium stopped answering during the read-back at", k)
			return 0
		}
		vals[k] = v
	}
	judge(func(k string) (string, int) {
		if vals[k] == "x" {
			return "x", 0
		}
		return vals[k], 1
	})
	return 0
}

// ---- the checks ----

// checkTree: every note of the run that Trilium holds is a child of the root, and the root
// lists each child once.
func checkTree() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("tlc: check tree: Trilium did not answer within 300 s of the heal")
		return 1
	}
	a := call("GET", "/etapi/notes/root", "", nil, 30*time.Second)
	if a.err != nil || a.status != 200 {
		fmt.Println("tlc: check tree: root:", a.err, a.text())
		return 1
	}
	var root struct {
		ChildNoteIds []string `json:"childNoteIds"`
	}
	json.Unmarshal(a.body, &root)
	seen := map[string]int{}
	for _, c := range root.ChildNoteIds {
		seen[c]++
	}
	bad := 0
	for c, n := range seen {
		if n > 1 {
			bad++
			fmt.Printf("tlc: check tree: the root lists %s %d times\n", c, n)
		}
	}
	by, _ := opsByKey()
	held := 0
	for k := range by {
		id := noteID(k)
		g := call("GET", "/etapi/notes/"+id, "", nil, 30*time.Second)
		if g.status != 200 {
			continue
		}
		held++
		if seen[id] == 0 {
			bad++
			fmt.Printf("tlc: check tree: %s exists but the root does not list it\n", id)
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("tlc: check tree: %d notes of the run, all under the root\n", held)
	return 0
}

func checkServes() int {
	id := fmt.Sprintf("hydoS%dT%d", seed(), time.Now().UnixNano()%1000000)
	a := call("POST", "/etapi/create-note", "application/json", jsonBody(map[string]any{
		"parentNoteId": "root", "noteId": id, "title": "hydo-serves", "type": "text", "content": "s",
	}), 20*time.Second)
	if a.err != nil || a.status/100 != 2 {
		fmt.Println("tlc: check serves: create:", a.err, a.text())
		return 1
	}
	g := call("GET", "/etapi/notes/"+id, "", nil, 20*time.Second)
	if g.err != nil || g.status != 200 {
		fmt.Println("tlc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/etapi/notes/"+id, "", nil, 20*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: tlc ready|init|op save|readback|check tree|check serves")
		os.Exit(2)
	}
	var rc int
	switch os.Args[1] {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op":
		if len(os.Args) > 2 && os.Args[2] == "save" {
			rc = opSave()
		} else {
			rc = 2
		}
	case "readback":
		rc = readBack()
	case "check":
		switch {
		case len(os.Args) > 2 && os.Args[2] == "tree":
			rc = checkTree()
		case len(os.Args) > 2 && os.Args[2] == "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	default:
		rc = 2
	}
	os.Exit(rc)
}
