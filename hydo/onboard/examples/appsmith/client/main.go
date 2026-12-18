// asc is the test client of the Appsmith example: the workload's queries (actions of the REST API
// plugin) through Appsmith's HTTP API, the read-back and the checks.
//
//	asc ready               Appsmith answers GET /api/v1/health with 200
//	asc init                the first user (POST /api/v1/users/super), the workspace hydo, the
//	                        application hydo and its first page
//	asc op save             one query of the command: its create, one or two edits of its path,
//	                        and in one command of four a delete
//	asc op dup              two clients at once create a query with one name on the page
//	asc readback            the final: of the messages check: each query write's effect
//	asc check names         no two queries of the page have one name, and no name was
//	                        acknowledged twice
//	asc check serves        Appsmith saves a new query and shows it
//
// Appsmith listens on 10.89.0.11:80. The client signs in as the first user, whom init makes, and
// keeps the session cookie in /data/asc/session; a new login after a 401 runs under a file lock.
// Every request carries X-Requested-By: Appsmith, as the editor's do.
//
// Keys and values. A query is the register a<n> (n is the command that made it), named
// H<seed>a<n>. Its value is its path /v<k>: k is the seq of the write that set it. The history w
// (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  POST /api/v1/actions (value v1)
//	edit    e  PUT /api/v1/actions/<id> with the action configuration (value v<seq>)
//	delete  x  DELETE /api/v1/actions/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The creates of one name have their own journal (dups).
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
	"sync"
	"syscall"
	"time"
)

const (
	base   = "http://10.89.0.11:80"
	keyDir = "/data/asc"
	email  = "hydo@example.com"
	pass   = "hydo-Appsmith-1" // the first user's password, set by init
	prog   = "asc"
	// the prefix of the events of a reaction (A=as.save_acked+<ms>:cut)
	eventPrefix = "as"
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

// seed is the run's seed. init keeps it in /data/asc/seed: the read-back, a final command, may run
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
// (A=as.save_acked+<ms>:cut, hydo explore --reactive-at as.save_acked@20).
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
	status   int
	body     []byte
	err      error
	cookies  []*http.Cookie
	location string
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
	return answer{status: resp.StatusCode, body: b, cookies: resp.Cookies(), location: resp.Header.Get("Location")}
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




func session() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "session"))
	return strings.TrimSpace(string(b))
}

func keepSession(c string) {
	appendSynced(filepath.Join(keyDir, "session.new"), c)
	os.Rename(filepath.Join(keyDir, "session.new"), filepath.Join(keyDir, "session"))
}

// cookieOf returns the SESSION cookie that an answer sets.
func cookieOf(a answer) string {
	for _, c := range a.cookies {
		if c.Name == "SESSION" {
			return c.Value
		}
	}
	return ""
}

func form(path string, v url.Values, extra map[string]string) answer {
	h := map[string]string{"Content-Type": "application/x-www-form-urlencoded", "X-Requested-By": "Appsmith"}
	for k, x := range extra {
		h[k] = x
	}
	return do("POST", path, h, []byte(v.Encode()), 120*time.Second)
}

// login signs the first user in; the answer is a redirect that sets the session cookie.
func login() bool {
	a := form("/api/v1/login", url.Values{"username": {email}, "password": {pass}}, nil)
	c := cookieOf(a)
	if a.err != nil || c == "" || strings.Contains(a.location, "error") {
		fmt.Fprintln(os.Stderr, "asc: login:", a.err, a.status, a.location)
		return false
	}
	keepSession(c)
	return true
}

// relogin makes a new session, one process at a time (flock), unless another process made one
// since `old` was read.
func relogin(old string) bool {
	f, err := os.OpenFile(filepath.Join(keyDir, "login.lock"), os.O_CREATE|os.O_RDWR, 0o644)
	if err != nil {
		return false
	}
	defer f.Close()
	syscall.Flock(int(f.Fd()), syscall.LOCK_EX)
	defer syscall.Flock(int(f.Fd()), syscall.LOCK_UN)
	if s := session(); s != "" && s != old {
		return true
	}
	return login()
}

// call sends one JSON request with the session; on 401 it signs in again and sends it once more.
func call(method, path string, body any, timeout time.Duration) answer {
	var b []byte
	if body != nil {
		b = jsonBody(body)
	}
	s := session()
	send := func(s string) answer {
		h := map[string]string{"Cookie": "SESSION=" + s, "X-Requested-By": "Appsmith"}
		if body != nil {
			h["Content-Type"] = "application/json"
		}
		return do(method, path, h, b, timeout)
	}
	a := send(s)
	if a.err == nil && a.status == 401 && relogin(s) {
		a = send(session())
	}
	return a
}

// data returns the answer's "data" object.
func data(a answer) map[string]any {
	d, _ := a.obj()["data"].(map[string]any)
	return d
}

func name(key string) string { return fmt.Sprintf("H%d%s", seed(), key) }

// conf: the ids that init stored, "<name> <id>" per line.
func conf() map[string]string {
	out := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "conf")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = f[1]
		}
	}
	return out
}

func keep(k, id string) { appendSynced(filepath.Join(keyDir, "conf"), k+" "+id) }

// action is the body of a query of the REST API plugin on the page, with its path.
func action(nm, path string) map[string]any {
	c := conf()
	return map[string]any{
		"name":     nm,
		"pageId":   c["page"],
		"pluginId": c["plugin"],
		"datasource": map[string]any{
			"name":                    "DEFAULT_REST_DATASOURCE",
			"pluginId":                c["plugin"],
			"workspaceId":             c["workspace"],
			"datasourceConfiguration": map[string]any{"url": "http://127.0.0.1:9"},
		},
		"actionConfiguration": actionConfig(path),
	}
}

func actionConfig(path string) map[string]any {
	return map[string]any{"httpMethod": "GET", "path": path, "headers": []any{}, "queryParameters": []any{}, "body": "", "timeoutInMillisecond": 10000}
}

func actionIDs() map[string]string {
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
	a := do("GET", "/api/v1/health", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(readLines(filepath.Join(keyDir, "done"))) > 0 {
		fmt.Println("asc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	if session() == "" || !login() {
		a := form("/api/v1/users/super", url.Values{
			"name": {"hydo"}, "email": {email}, "password": {pass},
			"allowCollectingAnonymousData": {"false"}, "signupForNewsletter": {"false"},
			"role": {"engineer"}, "useCase": {"just exploring"},
		}, map[string]string{"Origin": "http://appsmith"})
		c := cookieOf(a)
		if a.err != nil || c == "" {
			fmt.Println("asc: init: the first user:", a.err, a.status, a.location, a.text())
			return 1
		}
		keepSession(c)
	}
	c := conf()
	if c["workspace"] == "" {
		a := call("POST", "/api/v1/workspaces", map[string]any{"name": "hydo"}, 120*time.Second)
		if id := str(data(a), "id"); a.err != nil || a.status/100 != 2 || id == "" {
			fmt.Println("asc: init: workspace:", a.err, a.text())
			return 1
		} else {
			keep("workspace", id)
		}
	}
	c = conf()
	if c["page"] == "" {
		a := call("POST", "/api/v1/applications?workspaceId="+c["workspace"], map[string]any{"name": "hydo", "workspaceId": c["workspace"]}, 120*time.Second)
		d := data(a)
		pages, _ := d["pages"].([]any)
		pid := ""
		if len(pages) > 0 {
			if p, ok := pages[0].(map[string]any); ok {
				pid = str(p, "id")
			}
		}
		if a.err != nil || a.status/100 != 2 || str(d, "id") == "" || pid == "" {
			fmt.Println("asc: init: application:", a.err, a.text())
			return 1
		}
		keep("application", str(d, "id"))
		keep("page", pid)
	}
	c = conf()
	if c["plugin"] == "" {
		a := call("GET", "/api/v1/plugins?workspaceId="+c["workspace"], nil, 120*time.Second)
		var r struct {
			Data []struct {
				ID          string `json:"id"`
				PackageName string `json:"packageName"`
			} `json:"data"`
		}
		json.Unmarshal(a.body, &r)
		for _, p := range r.Data {
			if p.PackageName == "restapi-plugin" {
				keep("plugin", p.ID)
			}
		}
		if conf()["plugin"] == "" {
			fmt.Println("asc: init: no REST API plugin:", a.err, a.text())
			return 1
		}
	}
	appendSynced(filepath.Join(keyDir, "done"), "init")
	fmt.Println("asc: init: the first user, the workspace, the application and its page", conf()["page"])
	return 0
}

// ---- the workload ----

// serial: with the file /etc/asc-serial (the contrast's root), the two creates of a dup command
// run one after the other instead of at once.
func serial() bool {
	_, err := os.Stat("/etc/asc-serial")
	return err == nil
}

// opSave: the command's query. The create, then one or two edits of its path, and in one command
// of four a delete. A write whose outcome is not certain ends the command.
func opSave() int {
	r := rng()
	key := "a" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/api/v1/actions", action(name(key), "/v1"), 120*time.Second)
	oc, why := outcome(a)
	id := str(data(a), "id")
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
		a := call("PUT", "/api/v1/actions/"+id, map[string]any{"actionConfiguration": actionConfig("/" + o.val)}, 120*time.Second)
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
		a := call("DELETE", "/api/v1/actions/"+id, nil, 120*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
	}
	return 0
}

// opDup: two clients at once create a query named H<seed>d<k>, k = the command's id, on the page.
// Appsmith refuses a name that the page already has ("... already exists", 409), so at most one
// of the two may be acknowledged. The journal dups keeps "<id> <outcome> <name> <action id>".
func opDup() int {
	nm := name("d" + strconv.Itoa(cmdID()))
	var wg sync.WaitGroup
	for j := 0; j < 2; j++ {
		wg.Add(1)
		go func(j int) {
			defer wg.Done()
			id := fmt.Sprintf("dup.%d.%d", cmdID(), j)
			hrec("n", cmdID()*2+j, "invoke", "dup", "n", id)
			a := call("POST", "/api/v1/actions", action(nm, "/d"), 120*time.Second)
			oc, why := outcome(a)
			aid := str(data(a), "id")
			if aid == "" {
				aid = "-"
			}
			appendSynced(filepath.Join(keyDir, "dups"), fmt.Sprintf("%s %s %s %s", id, oc, nm, aid))
			hrec("n", cmdID()*2+j, map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "dup", "n", id)
			if oc == "ack" {
				event(eventPrefix + ".dup_acked")
			} else if oc == "unknown" {
				fmt.Fprintf(os.Stderr, "asc: %s: %s: %s\n", id, oc, why)
			}
		}(j)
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
			a := call("GET", "/api/v1/actions?applicationId="+conf()["application"], nil, 30*time.Second)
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

type act struct{ id, name, path string }

// actions lists the queries of the application (the editor's, unpublished view).
func actions() ([]act, error) {
	a := call("GET", "/api/v1/actions?applicationId="+conf()["application"], nil, 120*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, fmt.Errorf("GET /api/v1/actions: %v %s", a.err, a.text())
	}
	var r struct {
		Data []struct {
			ID                  string `json:"id"`
			Name                string `json:"name"`
			PageID              string `json:"pageId"`
			ActionConfiguration struct {
				Path string `json:"path"`
			} `json:"actionConfiguration"`
		} `json:"data"`
	}
	if err := json.Unmarshal(a.body, &r); err != nil {
		return nil, err
	}
	var out []act
	for _, d := range r.Data {
		out = append(out, act{d.ID, d.Name, d.ActionConfiguration.Path})
	}
	return out, nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Appsmith did not answer within 300 s of the heal")
		return 0
	}
	as, err := actions()
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	count := map[string]int{}
	val := map[string]string{}
	prefix := fmt.Sprintf("H%da", seed())
	for _, x := range as {
		if !strings.HasPrefix(x.name, prefix) {
			continue
		}
		k := strings.TrimPrefix(x.name, fmt.Sprintf("H%d", seed()))
		count[k]++
		val[k] = strings.TrimPrefix(x.path, "/")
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

// checkNames: no two queries of the application share a name, and no name of the dup commands was
// acknowledged twice.
func checkNames() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("asc: check names: Appsmith did not answer within 300 s of the heal")
		return 1
	}
	as, err := actions()
	if err != nil {
		fmt.Println("asc: check names:", err)
		return 1
	}
	bad := 0
	byName := map[string][]string{}
	for _, x := range as {
		byName[x.name] = append(byName[x.name], x.id)
	}
	var names []string
	for n := range byName {
		names = append(names, n)
	}
	sort.Strings(names)
	for _, n := range names {
		if len(byName[n]) > 1 {
			bad++
			fmt.Printf("asc: check names: %d queries of the page are named %s: %s\n", len(byName[n]), n, strings.Join(byName[n], " "))
		}
	}
	acked := map[string][]string{}
	for _, l := range readLines(filepath.Join(keyDir, "dups")) {
		f := strings.Fields(l)
		if len(f) == 4 && f[1] == "ack" {
			acked[f[2]] = append(acked[f[2]], f[0])
		}
	}
	n2 := 0
	for n, ids := range acked {
		n2++
		if len(ids) > 1 {
			sort.Strings(ids)
			bad++
			fmt.Printf("asc: check names: both creates of %s were acknowledged (%s)\n", n, strings.Join(ids, " "))
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("asc: check names: %d queries, %d names of the dup commands, each once\n", len(as), n2)
	return 0
}

func checkServes() int {
	nm := fmt.Sprintf("Serves%d", time.Now().UnixNano()%1000000)
	a := call("POST", "/api/v1/actions", action(nm, "/s"), 120*time.Second)
	id := str(data(a), "id")
	if a.err != nil || a.status/100 != 2 || id == "" {
		fmt.Println("asc: check serves: create:", a.err, a.text())
		return 1
	}
	if g := call("GET", "/api/v1/actions?applicationId="+conf()["application"], nil, 60*time.Second); g.err != nil || g.status != 200 || !strings.Contains(string(g.body), nm) {
		fmt.Println("asc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/v1/actions/"+id, nil, 60*time.Second)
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
	case "op dup":
		rc = opDup()
	case "readback ":
		rc = readBack()
	case "check names":
		rc = checkNames()
	case "check serves":
		rc = checkServes()
	default:
		fmt.Fprintln(os.Stderr, "usage: asc ready|init|op save|op dup|readback|check names|check serves")
		rc = 2
	}
	os.Exit(rc)
}
