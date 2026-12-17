// wjc is the test client of the Wiki.js example: the workload's page creates, edits and deletes
// through Wiki.js's GraphQL API, the read-back and the checks.
//
//	wjc ready               Wiki.js answers GET /healthz
//	wjc init                the setup (POST /finalize: the administrator), the sign-in, and the
//	                        three shared pages hydo/s1 to hydo/s3
//	wjc op page             one page of its own: a create, one or two edits, a view after each
//	                        write, and a delete in one command of four
//	wjc op shared           two edits of one of the shared pages, with a view before each
//	wjc readback            the final: of the messages check: each write of the own pages, read
//	                        back from the page's source
//	wjc check view          every page's view (GET /<path>, the page that a reader sees) and its
//	                        stored render show the page's current source
//	wjc check history       every acknowledged edit is the page's current source or a version of
//	                        its history
//	wjc check serves        Wiki.js takes a new page and shows it
//
// Wiki.js listens on 10.89.0.11:3000. Each page's source holds its value twice, as
// "mark:<value>:mark", so that the source, the stored render and the view can each be read.
//
// Keys and values. An own page is the register c<n> (n is the command that made it), at the path
// hydo/c<n>-<seed>. Its value is v<k>: k is the seq of the write that set it. The history w (a
// messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  pages.create (value v1)
//	edit    e  pages.update (value v<seq>)
//	delete  x  pages.delete (value x)
//
// A shared page s<n> takes the values u<cmd>.<i> of the commands op shared. Their outcomes go to
// /data/wjc/shared, not to the messages check: two commands edit the same page at once, so no
// write is the last one.
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): an answer with
// responseResult.succeeded true acknowledges; succeeded false fails (Wiki.js said that the write
// failed); every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes, and no write is sent again.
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
	"regexp"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	base     = "http://10.89.0.11:3000"
	stateDir = "/tmp/wjc"
	keyDir   = "/data/wjc"
	email    = "admin@example.test"
	password = "hydo-wiki-admin-1"
	nShared  = 3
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

// seed is the run's seed. init keeps it in /data/wjc/seed: the read-back, a final command, may run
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
// (A=wj.edit_sent+<ms>:kill-now-wikijs).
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

// ---------------------------------------------------------------------------------------------
// HTTP and GraphQL

type answer struct {
	status int
	body   []byte
	hdr    http.Header
	err    error
}

func (a answer) text() string {
	t := strings.TrimSpace(string(a.body))
	if len(t) > 300 {
		t = t[:300]
	}
	if a.err != nil {
		return a.err.Error()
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
		return answer{status: resp.StatusCode, hdr: resp.Header, err: err}
	}
	return answer{status: resp.StatusCode, body: b, hdr: resp.Header}
}

func tokenFile() string { return filepath.Join(stateDir, "token") }

func token() string {
	l := readLines(tokenFile())
	if len(l) == 0 {
		return ""
	}
	return l[0]
}

func saveToken(t string) {
	os.MkdirAll(stateDir, 0o755)
	tmp := tokenFile() + ".tmp" + strconv.Itoa(os.Getpid())
	os.WriteFile(tmp, []byte(t+"\n"), 0o644)
	os.Rename(tmp, tokenFile())
}

// gqlResult is one GraphQL answer: data, the first error's message, and the HTTP answer.
type gqlResult struct {
	a    answer
	data map[string]any
	errs string
}

func gqlOnce(query string, vars map[string]any, tok string, timeout time.Duration) gqlResult {
	b, _ := json.Marshal(map[string]any{"query": query, "variables": vars})
	h := map[string]string{"Content-Type": "application/json"}
	if tok != "" {
		h["Authorization"] = "Bearer " + tok
	}
	a := do("POST", "/graphql", h, b, timeout)
	r := gqlResult{a: a}
	if a.err != nil || a.status != 200 {
		return r
	}
	if nt := a.hdr.Get("new-jwt"); nt != "" {
		saveToken(nt)
	}
	var m struct {
		Data   map[string]any   `json:"data"`
		Errors []map[string]any `json:"errors"`
	}
	if json.Unmarshal(a.body, &m) != nil {
		r.errs = "not JSON: " + a.text()
		return r
	}
	r.data = m.Data
	if len(m.Errors) > 0 {
		r.errs, _ = m.Errors[0]["message"].(string)
		if r.errs == "" {
			r.errs = "error"
		}
	}
	return r
}

// signIn takes the lock file, so that parallel commands sign in once: Wiki.js lets an address
// sign in 5 times a minute.
func signIn(old string) error {
	os.MkdirAll(stateDir, 0o755)
	lf, err := os.OpenFile(filepath.Join(stateDir, "lock"), os.O_CREATE|os.O_RDWR, 0o644)
	if err == nil {
		syscall.Flock(int(lf.Fd()), syscall.LOCK_EX)
		defer lf.Close()
	}
	if t := token(); t != "" && t != old {
		return nil
	}
	var last string
	for try := 0; try < 4; try++ {
		r := gqlOnce(`mutation($u:String!,$p:String!){authentication{login(username:$u,password:$p,strategy:"local"){responseResult{succeeded errorCode message} jwt}}}`,
			map[string]any{"u": email, "p": password}, "", 30*time.Second)
		if t, _ := dig(r.data, "authentication", "login", "jwt").(string); t != "" {
			saveToken(t)
			return nil
		}
		last = r.errs + " " + r.a.text()
		time.Sleep(time.Duration(5+try*10) * time.Second)
	}
	return fmt.Errorf("sign-in: %s", last)
}

func forbidden(r gqlResult) bool {
	e := strings.ToLower(r.errs)
	return r.a.status == 401 || r.a.status == 403 || strings.Contains(e, "forbidden") || strings.Contains(e, "unauthorized")
}

// gql sends one GraphQL request as the administrator. A request that Wiki.js turned away for its
// token (it did not run it) is sent once more after a new sign-in.
func gql(query string, vars map[string]any, timeout time.Duration) gqlResult {
	if token() == "" {
		if err := signIn(""); err != nil {
			return gqlResult{a: answer{err: err}}
		}
	}
	for try := 0; ; try++ {
		t := token()
		r := gqlOnce(query, vars, t, timeout)
		if !forbidden(r) || try > 0 {
			return r
		}
		if err := signIn(t); err != nil {
			return gqlResult{a: answer{err: err}}
		}
	}
}

func dig(m any, path ...string) any {
	for _, p := range path {
		mm, ok := m.(map[string]any)
		if !ok {
			return nil
		}
		m = mm[p]
	}
	return m
}

func num(v any) int {
	if f, ok := v.(float64); ok {
		return int(f)
	}
	return 0
}

// result reads responseResult under data.pages.<field>.
func result(r gqlResult, field string) (ok bool, code int, msg string) {
	rr, _ := dig(r.data, "pages", field, "responseResult").(map[string]any)
	if rr == nil {
		return false, -1, ""
	}
	s, _ := rr["succeeded"].(bool)
	m, _ := rr["message"].(string)
	sl, _ := rr["slug"].(string)
	return s, num(rr["errorCode"]), sl + ": " + m
}

// outcome maps an answer of a page mutation to ack, failed or unknown.
func outcome(r gqlResult, field string) (string, string) {
	if r.a.err != nil {
		return "unknown", r.a.err.Error()
	}
	if r.a.status != 200 {
		return "unknown", r.a.text()
	}
	ok, code, msg := result(r, field)
	switch {
	case ok:
		return "ack", ""
	case code >= 0:
		return "failed", fmt.Sprintf("errorCode %d %s", code, msg)
	}
	return "unknown", "no responseResult: " + r.errs + " " + r.a.text()
}

// ---------------------------------------------------------------------------------------------
// Pages

func pagePath(key string) string {
	if strings.HasPrefix(key, "s") {
		return "hydo/" + key
	}
	return fmt.Sprintf("hydo/%s-%d", key, seed())
}

func content(key, val string) string {
	return fmt.Sprintf("# hydo %s\n\nThe value of %s is mark:%s:mark.\n\nmark:%s:mark\n", key, key, val, val)
}

var markRe = regexp.MustCompile(`mark:([A-Za-z0-9.]+):mark`)

// marks gives the values that a text holds, in order, without repeats.
func marks(s string) []string {
	var out []string
	seen := map[string]bool{}
	for _, m := range markRe.FindAllStringSubmatch(s, -1) {
		if !seen[m[1]] {
			seen[m[1]] = true
			out = append(out, m[1])
		}
	}
	return out
}

func one(vs []string) string {
	switch len(vs) {
	case 0:
		return "none"
	case 1:
		return vs[0]
	}
	return strings.Join(vs, "+")
}

const qCreate = `mutation($c:String!,$p:String!,$t:String!){pages{create(content:$c,description:"",editor:"markdown",isPublished:true,isPrivate:false,locale:"en",path:$p,tags:[],title:$t){responseResult{succeeded errorCode slug message} page{id}}}}`
const qUpdate = `mutation($id:Int!,$c:String!,$p:String!,$t:String!){pages{update(id:$id,content:$c,description:"",editor:"markdown",isPublished:true,isPrivate:false,locale:"en",path:$p,tags:[],title:$t){responseResult{succeeded errorCode slug message}}}}`
const qDelete = `mutation($id:Int!){pages{delete(id:$id){responseResult{succeeded errorCode slug message}}}}`
const qByPath = `query($p:String!){pages{singleByPath(path:$p,locale:"en"){id content render updatedAt}}}`

func create(key, val string) (gqlResult, int) {
	r := gql(qCreate, map[string]any{"c": content(key, val), "p": pagePath(key), "t": "hydo " + key}, 90*time.Second)
	return r, num(dig(r.data, "pages", "create", "page", "id"))
}

func update(id int, key, val string) gqlResult {
	return gql(qUpdate, map[string]any{"id": id, "c": content(key, val), "p": pagePath(key), "t": "hydo " + key}, 90*time.Second)
}

type stored struct {
	found        bool
	id           int
	source       string
	render       string
	err          string
	sourceMarks  []string
	renderMarks  []string
	updatedAtRaw string
}

func readPage(key string) stored {
	r := gql(qByPath, map[string]any{"p": pagePath(key)}, 60*time.Second)
	if r.a.err != nil || r.a.status != 200 {
		return stored{err: r.a.text()}
	}
	p, _ := dig(r.data, "pages", "singleByPath").(map[string]any)
	if p == nil {
		if r.errs != "" && !strings.Contains(strings.ToLower(r.errs), "not exist") && !strings.Contains(strings.ToLower(r.errs), "invalid page") {
			return stored{err: r.errs}
		}
		return stored{}
	}
	s := stored{found: true, id: num(p["id"])}
	s.source, _ = p["content"].(string)
	s.render, _ = p["render"].(string)
	s.updatedAtRaw, _ = p["updatedAt"].(string)
	s.sourceMarks, s.renderMarks = marks(s.source), marks(s.render)
	return s
}

// view is the page that a reader sees: GET /<path>, as a guest. It comes from Wiki.js's page cache
// (data/cache/<hash>.bin) when that has the page.
func view(key string) (int, []string, string) {
	a := do("GET", "/"+pagePath(key), nil, nil, 30*time.Second)
	if a.err != nil {
		return 0, nil, a.err.Error()
	}
	return a.status, marks(string(a.body)), ""
}

// ---------------------------------------------------------------------------------------------
// Commands

func ready() int {
	a := do("GET", "/healthz", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func sharedIDs() map[string]int {
	out := map[string]int{}
	for _, l := range readLines(filepath.Join(keyDir, "shared-ids")) {
		f := strings.Fields(l)
		if len(f) == 2 {
			out[f[0]] = atoiDef(f[1], 0)
		}
	}
	return out
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if len(sharedIDs()) == nShared {
		fmt.Println("wjc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	if len(readLines(filepath.Join(keyDir, "setup"))) == 0 {
		b, _ := json.Marshal(map[string]any{"adminEmail": email, "adminPassword": password, "adminPasswordConfirm": password,
			"siteUrl": base, "telemetry": false})
		a := do("POST", "/finalize", map[string]string{"Content-Type": "application/json"}, b, 180*time.Second)
		if a.err != nil || a.status != 200 || !strings.Contains(string(a.body), `"ok":true`) {
			fmt.Println("wjc: init: finalize:", a.text())
			return 1
		}
		appendSynced(filepath.Join(keyDir, "setup"), "done")
	}
	// After the setup Wiki.js starts again in its normal mode.
	until := time.Now().Add(240 * time.Second)
	for {
		if err := signIn(""); err == nil {
			break
		} else if time.Now().After(until) {
			fmt.Println("wjc: init:", err)
			return 1
		}
		time.Sleep(3 * time.Second)
	}
	have := sharedIDs()
	for n := 1; n <= nShared; n++ {
		key := "s" + strconv.Itoa(n)
		if have[key] != 0 {
			continue
		}
		r, id := create(key, key+".0")
		if oc, why := outcome(r, "create"); oc != "ack" || id == 0 {
			fmt.Println("wjc: init: create", key, oc, why)
			return 1
		}
		appendSynced(filepath.Join(keyDir, "shared-ids"), fmt.Sprintf("%s %d", key, id))
		appendSynced(filepath.Join(keyDir, "shared"), key+" "+key+".0 ack")
	}
	fmt.Println("wjc: init: wiki set up, shared pages", sharedIDs())
	return 0
}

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
	event("wj.write_sent")
	if o.kind == "e" {
		event("wj.edit_sent")
	}
}

func finish(o op, oc string, pid int, why string) {
	appendSynced(filepath.Join(keyDir, "outcomes"), o.id()+" "+oc)
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	item := o.id()
	if pid != 0 {
		item += ";o=" + strconv.Itoa(pid)
	}
	hrec("w", cmdID(), t, "send", "w", item)
	if oc == "ack" {
		event("wj.write_acked")
	} else {
		fmt.Fprintf(os.Stderr, "wjc: %s: %s: %s\n", o.id(), oc, why)
	}
}

func pause(r *rand.Rand) { time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond) }

func opPage() int {
	r := rng()
	key := "c" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	res, pid := create(key, "v1")
	oc, why := outcome(res, "create")
	if oc == "ack" && pid == 0 {
		oc, why = "unknown", "no page id in the answer"
	}
	finish(o, oc, pid, why)
	if oc != "ack" {
		return 0
	}
	view(key)
	edits := 1 + r.IntN(2)
	for i := 0; i < edits; i++ {
		pause(r)
		seq++
		o := op{"e", key, seq, "v" + strconv.Itoa(seq)}
		begin(o)
		oc, why := outcome(update(pid, key, o.val), "update")
		finish(o, oc, pid, why)
		if oc != "ack" {
			return 0
		}
		view(key)
	}
	if r.IntN(4) == 0 {
		pause(r)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		oc, why := outcome(gql(qDelete, map[string]any{"id": pid}, 90*time.Second), "delete")
		finish(o, oc, pid, why)
	}
	return 0
}

func opShared() int {
	r := rng()
	ids := sharedIDs()
	key := "s" + strconv.Itoa(1+r.IntN(nShared))
	pid := ids[key]
	if pid == 0 {
		fmt.Fprintln(os.Stderr, "wjc: op shared: no id for", key)
		return 0
	}
	for i := 1; i <= 2; i++ {
		view(key)
		pause(r)
		val := fmt.Sprintf("u%d.%d", cmdID(), i)
		hrec("s", cmdID(), "invoke", "send", "s", key+"."+val)
		event("wj.edit_sent")
		oc, why := outcome(update(pid, key, val), "update")
		appendSynced(filepath.Join(keyDir, "shared"), key+" "+val+" "+oc)
		hrec("s", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "send", "s", key+"."+val)
		if oc != "ack" {
			fmt.Fprintf(os.Stderr, "wjc: %s %s: %s: %s\n", key, val, oc, why)
			return 0
		}
		event("wj.write_acked")
	}
	return 0
}

func opsByKey() (map[string][]op, map[string]string) {
	by := map[string][]op{}
	oc := map[string]string{}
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

// sharedOutcomes gives, for each shared page, its values and the outcome of each.
func sharedOutcomes() map[string]map[string]string {
	out := map[string]map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "shared")) {
		f := strings.Fields(l)
		if len(f) != 3 {
			continue
		}
		if out[f[0]] == nil {
			out[f[0]] = map[string]string{}
		}
		if prev, seen := out[f[0]][f[1]]; seen && prev != "unknown" && f[2] == "unknown" {
			continue
		}
		out[f[0]][f[1]] = f[2]
	}
	return out
}

func waitServing(until time.Time) bool {
	for {
		r := gql(`{pages{list(limit:1){id}}}`, nil, 15*time.Second)
		if r.a.err == nil && r.a.status == 200 && r.errs == "" {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Wiki.js did not answer within 300 s of the heal")
		return 0
	}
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
		st := readPage(k)
		if st.err != "" {
			fmt.Println("no read-back:", k, st.err)
			return 0
		}
		v := "x"
		if st.found {
			v = one(st.sourceMarks)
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
			case oc[o.id()] == "ack":
				it += ";s=ok"
				if i == lastAck {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the page is "+v)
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
	fmt.Printf("read back %d writes of %d pages\n", len(items), len(keys))
	return 0
}

// allKeys gives the own pages that may exist and the shared pages.
func allKeys() []string {
	by, _ := opsByKey()
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	for n := 1; n <= nShared; n++ {
		keys = append(keys, "s"+strconv.Itoa(n))
	}
	sort.Strings(keys)
	return keys
}

func checkView() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("wjc: check view: Wiki.js did not answer within 300 s of the heal")
		return 1
	}
	bad, pages := 0, 0
	for _, k := range allKeys() {
		st := readPage(k)
		if st.err != "" {
			fmt.Println("wjc: check view:", k, st.err)
			return 1
		}
		if !st.found {
			continue
		}
		pages++
		src := one(st.sourceMarks)
		if r := one(st.renderMarks); r != src {
			bad++
			fmt.Printf("wjc: check view: %s (page %d): the stored render shows %s, the source is %s\n", k, st.id, r, src)
		}
		code, vm, err := view(k)
		switch {
		case err != "":
			bad++
			fmt.Printf("wjc: check view: %s: GET /%s: %s\n", k, pagePath(k), err)
		case code != 200:
			bad++
			fmt.Printf("wjc: check view: %s: GET /%s answered %d\n", k, pagePath(k), code)
		case one(vm) != src:
			bad++
			fmt.Printf("wjc: check view: %s (page %d): a reader sees %s, the source is %s\n", k, st.id, one(vm), src)
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("wjc: check view: %d pages, each view and render shows its source\n", pages)
	return 0
}

const qHistory = `query($id:Int!){pages{history(id:$id,offsetPage:0,offsetSize:1000){trail{versionId actionType} total}}}`
const qVersion = `query($id:Int!,$v:Int!){pages{version(pageId:$id,versionId:$v){content action}}}`

// versions gives the values of a page's history.
func versions(pid int) (map[string]bool, error) {
	r := gql(qHistory, map[string]any{"id": pid}, 60*time.Second)
	if r.a.err != nil || r.a.status != 200 || r.errs != "" {
		return nil, fmt.Errorf("history of %d: %s %s", pid, r.errs, r.a.text())
	}
	out := map[string]bool{}
	trail, _ := dig(r.data, "pages", "history", "trail").([]any)
	for _, t := range trail {
		vid := num(dig(t, "versionId"))
		v := gql(qVersion, map[string]any{"id": pid, "v": vid}, 60*time.Second)
		c, _ := dig(v.data, "pages", "version", "content").(string)
		if v.a.err != nil || v.errs != "" {
			return nil, fmt.Errorf("version %d of %d: %s %s", vid, pid, v.errs, v.a.text())
		}
		for _, m := range marks(c) {
			out[m] = true
		}
	}
	return out, nil
}

func checkHistory() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("wjc: check history: Wiki.js did not answer within 300 s of the heal")
		return 1
	}
	acked := map[string][]string{}
	by, oc := opsByKey()
	for k, ops := range by {
		for _, o := range ops {
			if oc[o.id()] == "ack" && o.kind != "x" {
				acked[k] = append(acked[k], o.val)
			}
		}
	}
	for k, vs := range sharedOutcomes() {
		for v, o := range vs {
			if o == "ack" {
				acked[k] = append(acked[k], v)
			}
		}
	}
	bad, judged := 0, 0
	for _, k := range allKeys() {
		st := readPage(k)
		if st.err != "" {
			fmt.Println("wjc: check history:", k, st.err)
			return 1
		}
		if !st.found {
			continue
		}
		hist, err := versions(st.id)
		if err != nil {
			fmt.Println("wjc: check history:", err)
			return 1
		}
		cur := map[string]bool{}
		for _, m := range st.sourceMarks {
			cur[m] = true
		}
		var lost []string
		for _, v := range acked[k] {
			judged++
			if !cur[v] && !hist[v] {
				lost = append(lost, v)
			}
		}
		if len(lost) > 0 {
			sort.Strings(lost)
			bad += len(lost)
			fmt.Printf("wjc: check history: %s (page %d, now %s, %d versions): acknowledged edits in neither the page nor its history: %s\n",
				k, st.id, one(st.sourceMarks), len(hist), strings.Join(lost, " "))
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("wjc: check history: %d acknowledged values, each the page or a version of its history\n", judged)
	return 0
}

func checkServes() int {
	key := fmt.Sprintf("z%d", time.Now().UnixNano()%1000000)
	r, pid := create(key, "v1")
	if oc, why := outcome(r, "create"); oc != "ack" || pid == 0 {
		fmt.Println("wjc: check serves: create:", oc, why)
		return 1
	}
	code, vm, err := view(key)
	if err != "" || code != 200 || one(vm) != "v1" {
		fmt.Println("wjc: check serves: view:", code, one(vm), err)
		return 1
	}
	gql(qDelete, map[string]any{"id": pid}, 60*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: wjc ready|init|op page|op shared|readback|check view|check history|check serves")
		os.Exit(2)
	}
	arg := ""
	if len(os.Args) > 2 {
		arg = os.Args[2]
	}
	rc := 2
	switch os.Args[1] + " " + arg {
	case "ready ":
		rc = ready()
	case "init ":
		rc = initAll()
	case "op page":
		rc = opPage()
	case "op shared":
		rc = opShared()
	case "readback ":
		rc = readBack()
	case "check view":
		rc = checkView()
	case "check history":
		rc = checkHistory()
	case "check serves":
		rc = checkServes()
	}
	os.Exit(rc)
}
