// dmc is the test client of the Docmost example: the workload's pages through Docmost's HTTP API,
// the read-back and the checks.
//
//	dmc ready               Docmost answers GET /api/health with 200
//	dmc init                the workspace and its first user (POST /api/auth/setup), the space
//	                        hydo and the shared pages a0 to a9
//	dmc op save             one page of the command: its create, one or two edits of its content,
//	                        and in one command of four a delete
//	dmc op append           two clients at once append a paragraph to one shared page
//	dmc readback            the final: of the messages check: each page write's effect
//	dmc check appends       every append that Docmost acknowledged is in its page, once
//	dmc check serves        Docmost saves a new page and shows it
//
// Docmost listens on port 3000 of the address in $DMC_BASE (default below); its database is
// PostgreSQL and its collaboration lock and queues are in Redis. The client keeps the session
// token (the cookie authToken) in /data/dmc/token.
//
// Keys and values. A page is the register d<n> (n is the command that made it), titled
// hydo-d<n>-<seed> in the space hydo. Its value is its content, one paragraph v<k>: k is the seq of
// the write that set it. The history w (a messages check) has one id per write,
// <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/pages/create with the content v1 (Markdown)
//	edit    e  POST /api/pages/update with the content v<seq>, operation replace
//	delete  x  POST /api/pages/delete (the page goes to the trash; value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The appends have their own journal (appends).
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
	keyDir = "/data/dmc"
	email  = "hydo@example.com"
	pass   = "hydo-Docmost-1" // the first user's password, set by init
	prog   = "dmc"
	shared = 10 // the shared pages a0 to a9
	// the prefix of the events of a reaction (A=dm.save_acked+<ms>:cut)
	eventPrefix = "dm"
)

var base = envDef("DMC_BASE", "http://10.89.0.11:3000")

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

// seed is the run's seed. init keeps it in /data/dmc/seed: the read-back, a final command, may run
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

// ---- Docmost's API ----

// token is the session token that init or the last login stored; login makes a new one.
func token() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "token"))
	return strings.TrimSpace(string(b))
}

// cookieToken: the value of the cookie authToken in an answer's Set-Cookie headers.
func cookieToken(h http.Header) string {
	for _, c := range h.Values("Set-Cookie") {
		if strings.HasPrefix(c, "authToken=") {
			v := strings.TrimPrefix(c, "authToken=")
			if i := strings.IndexByte(v, ';'); i >= 0 {
				v = v[:i]
			}
			return v
		}
	}
	return ""
}

func saveToken(t string) {
	appendSynced(filepath.Join(keyDir, "token.new"), t)
	os.Rename(filepath.Join(keyDir, "token.new"), filepath.Join(keyDir, "token"))
}

// post sends a JSON POST and keeps the answer's headers (the session cookie).
func post(path string, hdr map[string]string, body any, timeout time.Duration) (answer, http.Header) {
	req, err := http.NewRequest("POST", base+path, bytes.NewReader(jsonBody(body)))
	if err != nil {
		return answer{err: err}, nil
	}
	req.Header.Set("Content-Type", "application/json")
	for k, v := range hdr {
		req.Header.Set(k, v)
	}
	c := &http.Client{Timeout: timeout}
	resp, err := c.Do(req)
	if err != nil {
		return answer{err: err}, nil
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	if err != nil {
		return answer{status: resp.StatusCode, err: err}, resp.Header
	}
	return answer{status: resp.StatusCode, body: b}, resp.Header
}

func login() bool {
	a, h := post("/api/auth/login", nil, map[string]any{"email": email, "password": pass}, 60*time.Second)
	t := cookieToken(h)
	if a.err != nil || a.status != 200 || t == "" {
		fmt.Fprintln(os.Stderr, "dmc: login:", a.err, a.text())
		return false
	}
	saveToken(t)
	return true
}

// call sends one POST with the session; on 401 it logs in once and sends it again (a request
// that got 401 did nothing).
func call(path string, body any, timeout time.Duration) answer {
	send := func() answer {
		a, _ := post(path, map[string]string{"Cookie": "authToken=" + token()}, body, timeout)
		return a
	}
	a := send()
	if a.err == nil && a.status == 401 && login() {
		a = send()
	}
	return a
}

// data is the object that Docmost's answers wrap: {"data": {...}, "success": true}.
func data(a answer) map[string]any {
	m := a.obj()
	if d, ok := m["data"].(map[string]any); ok {
		return d
	}
	return nil
}

func title(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

func spaceID() string { return strings.Join(readLines(filepath.Join(keyDir, "space")), "") }

// sharedIDs: the ids of the shared pages a0 to a9, from init's file.
func sharedIDs() []string {
	var out []string
	for _, l := range readLines(filepath.Join(keyDir, "shared")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out = append(out, f[1])
		}
	}
	return out
}

// pageIDs: key -> the id that the create's answer named, from the client's journal.
func pageIDs() map[string]string {
	out := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = f[1]
		}
	}
	return out
}

// page reads a page with its content as Markdown; status 404 when Docmost has none.
func page(id string) (map[string]any, answer) {
	a := call("/api/pages/info", map[string]any{"pageId": id, "format": "markdown"}, 60*time.Second)
	if a.status != 200 || a.err != nil {
		return nil, a
	}
	m := data(a)
	if m == nil {
		return nil, answer{status: a.status, body: a.body, err: fmt.Errorf("no JSON object")}
	}
	return m, a
}

// paragraphs: the non-empty lines of a page's Markdown content.
func paragraphs(m map[string]any) []string {
	var out []string
	for _, l := range strings.Split(str(m, "content"), "\n") {
		l = strings.TrimSpace(strings.ReplaceAll(l, "\\", ""))
		if l != "" {
			out = append(out, l)
		}
	}
	return out
}

// ---- init ----

func ready() int {
	a := do("GET", "/api/health", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("dmc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	// the workspace and its first user: POST /api/auth/setup answers with the session cookie
	if token() == "" || !login() {
		a, h := post("/api/auth/setup", nil, map[string]any{
			"name": "hydo", "email": email, "password": pass, "workspaceName": "hydo",
		}, 120*time.Second)
		t := cookieToken(h)
		if a.err != nil || a.status != 200 || t == "" {
			fmt.Println("dmc: init: setup:", a.err, a.text())
			if !login() {
				return 1
			}
		} else {
			saveToken(t)
		}
	}
	if spaceID() == "" {
		a := call("/api/spaces/create", map[string]any{"name": "hydo", "slug": "hydo"}, 60*time.Second)
		id := str(data(a), "id")
		if a.err != nil || a.status != 200 || id == "" {
			fmt.Println("dmc: init: space:", a.err, a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "space"), id)
	}
	for i := len(sharedIDs()); i < shared; i++ {
		a := call("/api/pages/create", map[string]any{"spaceId": spaceID(), "title": title("a" + strconv.Itoa(i))}, 60*time.Second)
		id := str(data(a), "id")
		if a.err != nil || a.status != 200 || id == "" {
			fmt.Println("dmc: init: shared page:", a.err, a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "shared"), fmt.Sprintf("a%d %s", i, id))
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("dmc: init: the first user, the space", spaceID(), "and", shared, "shared pages")
	return 0
}

// ---- the workload ----

// serial: with the file /etc/dmc-serial (the contrast's root), the two clients of an append
// command run one after the other instead of at once.
func serial() bool {
	_, err := os.Stat("/etc/dmc-serial")
	return err == nil
}

// opSave: the command's page. The create, then one or two edits of its content, and in one
// command of four a delete. A write whose outcome is not certain ends the command.
func opSave() int {
	r := rng()
	key := "d" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("/api/pages/create", map[string]any{"spaceId": spaceID(), "title": title(key), "content": "v1", "format": "markdown"}, 60*time.Second)
	oc, why := outcome(a)
	id := str(data(a), "id")
	if oc == "ack" && id == "" {
		oc, why = "unknown", "no id: "+a.text()
	}
	if oc == "ack" {
		appendSynced(filepath.Join(keyDir, "ids"), fmt.Sprintf("%s %s", key, id))
	}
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
		a := call("/api/pages/update", map[string]any{"pageId": id, "content": o.val, "operation": "replace", "format": "markdown"}, 60*time.Second)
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
		a := call("/api/pages/delete", map[string]any{"pageId": id}, 60*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
	}
	return 0
}

// opAppend: two clients at once append a paragraph to the shared page a<k>, k = (the command's
// id / 2) mod 10, so that two commands in a row also meet on one page. Each answer goes to the
// journal appends: "<id> <outcome> a<k> <page id> <text>".
func opAppend() int {
	ids := sharedIDs()
	if len(ids) < shared {
		fmt.Fprintln(os.Stderr, "dmc: append: init made", len(ids), "shared pages")
		return 0
	}
	k := (cmdID() / 2) % shared
	pg := ids[k]
	var wg sync.WaitGroup
	for c := 0; c < 2; c++ {
		wg.Add(1)
		go func(c int) {
			defer wg.Done()
			id := fmt.Sprintf("app.%d.%d", cmdID(), c)
			text := fmt.Sprintf("t%dx%d", cmdID(), c)
			hrec("l", cmdID()*2+c, "invoke", "append", "l", id)
			appendSynced(filepath.Join(keyDir, "appends"), fmt.Sprintf("%s unknown a%d %s %s", id, k, pg, text))
			a := call("/api/pages/update", map[string]any{"pageId": pg, "content": text, "operation": "append", "format": "markdown"}, 60*time.Second)
			oc, why := outcome(a)
			appendSynced(filepath.Join(keyDir, "appends"), fmt.Sprintf("%s %s a%d %s %s", id, oc, k, pg, text))
			hrec("l", cmdID()*2+c, map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "append", "l", id)
			if oc == "ack" {
				event(eventPrefix + ".append_acked")
			} else {
				fmt.Fprintf(os.Stderr, "dmc: %s: %s: %s\n", id, oc, why)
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

// noReadBack says why the read-back read nothing, on its output and on the console (the run's
// log keeps the console; the final command's output stays in the guest).
func noReadBack(f string, a ...any) int {
	line := "no read-back: " + fmt.Sprintf(f, a...)
	fmt.Println(line)
	if c, err := os.OpenFile("/dev/console", os.O_WRONLY, 0); err == nil {
		fmt.Fprintln(c, "dmc: "+line)
		c.Close()
	}
	return 0
}

func waitServing(until time.Time) bool {
	for {
		if ready() == 0 {
			a := call("/api/spaces/info", map[string]any{"spaceId": spaceID()}, 20*time.Second)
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

// titles lists the pages at the top of the space hydo by title: key -> how many hold the title.
func titles() (map[string]int, error) {
	out := map[string]int{}
	suffix := fmt.Sprintf("-%d", seed())
	cursor := ""
	for n := 0; n < 200; n++ {
		body := map[string]any{"spaceId": spaceID(), "limit": 100}
		if cursor != "" {
			body["cursor"] = cursor
		}
		a := call("/api/pages/sidebar-pages", body, 60*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, fmt.Errorf("POST /api/pages/sidebar-pages: %v %s", a.err, a.text())
		}
		var r struct {
			Data struct {
				Items []struct {
					Title string `json:"title"`
				} `json:"items"`
				Meta struct {
					HasNextPage bool   `json:"hasNextPage"`
					NextCursor  string `json:"nextCursor"`
				} `json:"meta"`
			} `json:"data"`
		}
		if err := json.Unmarshal(a.body, &r); err != nil {
			return nil, err
		}
		for _, p := range r.Data.Items {
			if strings.HasPrefix(p.Title, "hydo-d") && strings.HasSuffix(p.Title, suffix) {
				out[strings.TrimSuffix(strings.TrimPrefix(p.Title, "hydo-"), suffix)]++
			}
		}
		if !r.Data.Meta.HasNextPage || r.Data.Meta.NextCursor == "" {
			return out, nil
		}
		cursor = r.Data.Meta.NextCursor
	}
	return out, nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		return noReadBack("Docmost did not answer within 300 s of the heal")
	}
	by, _ := opsByKey()
	ids := pageIDs()
	listed, err := titles()
	if err != nil {
		return noReadBack("%v", err)
	}
	vals := map[string]string{}
	for k := range by {
		id, ok := ids[k]
		if !ok {
			// no acknowledged create: the space's list says whether one exists
			if listed[k] > 0 {
				vals[k] = "v1"
			} else {
				vals[k] = "x"
			}
			continue
		}
		m, a := page(id)
		switch {
		case a.err == nil && a.status == 404:
			vals[k] = "x"
		case a.err != nil || a.status != 200:
			return noReadBack("POST /api/pages/info %v: %v %v", id, a.err, a.text())
		case m["deletedAt"] != nil:
			vals[k] = "x"
		default:
			vals[k] = strings.Join(paragraphs(m), " ")
			if vals[k] == "" {
				vals[k] = "(empty)"
			}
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

// checkAppends: every paragraph whose append Docmost acknowledged is in its page, and no
// paragraph of the workload is there twice.
func checkAppends() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("dmc: check appends: Docmost did not answer within 300 s of the heal")
		return 1
	}
	type ans struct{ id, text string }
	acked := map[string][]ans{}
	label := map[string]string{}
	last := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "appends")) {
		f := strings.Fields(l)
		if len(f) == 5 {
			last[f[0]] = l
		}
	}
	n := 0
	for _, l := range last {
		f := strings.Fields(l)
		if f[1] != "ack" {
			continue
		}
		acked[f[3]] = append(acked[f[3]], ans{f[0], f[4]})
		label[f[3]] = f[2]
		n++
	}
	var pages []string
	for p := range acked {
		pages = append(pages, p)
	}
	sort.Strings(pages)
	bad := 0
	for _, p := range pages {
		m, a := page(p)
		if a.err != nil || a.status != 200 {
			fmt.Println("dmc: check appends: POST /api/pages/info", p, a.err, a.text())
			return 1
		}
		count := map[string]int{}
		for _, t := range paragraphs(m) {
			count[t]++
		}
		var missing, twice []string
		for _, x := range acked[p] {
			if count[x.text] == 0 {
				missing = append(missing, x.id+" ("+x.text+")")
			}
		}
		for t, c := range count {
			if c > 1 {
				twice = append(twice, fmt.Sprintf("%s %d times", t, c))
			}
		}
		sort.Strings(missing)
		sort.Strings(twice)
		if len(missing) > 0 {
			bad++
			fmt.Printf("dmc: check appends: %s (page %s) lacks %d acknowledged appends: %s; it holds %d paragraphs\n",
				label[p], p, len(missing), strings.Join(missing, " "), len(paragraphs(m)))
		}
		if len(twice) > 0 {
			bad++
			fmt.Printf("dmc: check appends: %s (page %s) holds paragraphs more than once: %s\n", label[p], p, strings.Join(twice, " "))
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("dmc: check appends: %d acknowledged appends of %d pages are there\n", n, len(pages))
	return 0
}

func checkServes() int {
	a := call("/api/pages/create", map[string]any{"spaceId": spaceID(), "title": fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000), "content": "serves", "format": "markdown"}, 60*time.Second)
	id := str(data(a), "id")
	if a.err != nil || a.status != 200 || id == "" {
		fmt.Println("dmc: check serves: create:", a.err, a.text())
		return 1
	}
	if _, g := page(id); g.err != nil || g.status != 200 {
		fmt.Println("dmc: check serves: read:", g.err, g.text())
		return 1
	}
	call("/api/pages/delete", map[string]any{"pageId": id}, 30*time.Second)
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
	case "op append":
		rc = opAppend()
	case "readback ":
		rc = readBack()
	case "check appends":
		rc = checkAppends()
	case "check serves":
		rc = checkServes()
	default:
		fmt.Fprintln(os.Stderr, "usage: dmc ready|init|op save|op append|readback|check appends|check serves")
		rc = 2
	}
	os.Exit(rc)
}
