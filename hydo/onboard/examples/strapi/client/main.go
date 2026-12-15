// stc is the test client of the Strapi example: the workload's writes of articles and uploads
// through Strapi's REST API and its admin API, the read-back and the final checks.
//
//	stc ready              Strapi answers /_health
//	stc init               the first admin, a full-access API token, and the two articles h1, h2
//	stc op <kind>          one write of the history w; the composer's HYDO_* variables drive it
//	stc readback           the final: of the messages check: each write's effect, read back
//	stc check versions     every article has one draft and at most one published version
//	stc check serves       Strapi takes a new article and shows it
//	stc api <METHOD> <path> [<json>]   one request with the API token (for a look by hand)
//
// Strapi listens on 10.89.0.13:1337. The REST API (/api/...) is called with the API token that
// init creates and keeps in /data/stc/token. Publishing and unpublishing go through the admin
// API's content manager, as the admin panel's buttons do, signed in as the first admin.
//
// Keys and values. An article is the register a<n> (n is the command that created it). Its
// value is "<draft>/<published>": the version in the draft's title and the version in the
// published title, "-" while it is not published; "x" after its delete. Its code is
// "a<n>-<seed>", an attribute with `unique: true`. An upload is the register u<n>: the first 12
// hex digits of its bytes' sha256. The history w (a messages check) has one id per write,
// <letter>.<key>.<seq>.<value>:
//
//	create     c  POST /api/articles?status=published; an answer that is not certain is sent again
//	              with the same code, at most 3 times
//	draft      e  PUT /api/articles/<documentId>?status=draft: a new title in the draft only
//	update     e  PUT /api/articles/<documentId>?status=published: a new title, published
//	publish    p  POST /content-manager/.../<documentId>/actions/publish
//	unpublish  p  POST /content-manager/.../<documentId>/actions/unpublish
//	delete     x  DELETE /api/articles/<documentId>
//	upload     u  POST /api/upload, a file of 1 to 64 KiB
//
// h1 and h2, init's two articles, are not registers: the hot commands write them from several
// commands at once (`hot` updates with a publish, `hotpub` publishes), and the check `versions`
// judges them.
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes.
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"mime/multipart"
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
	base     = "http://10.89.0.13:1337"
	stateDir = "/tmp/stc"
	keyDir   = "/data/stc"
	admin    = "admin@strapi.test"
	adminPw  = "Hydo-admin-1"
	ctype    = "api::article.article"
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

// seed is the run's seed. init keeps it in /data/stc/seed: the read-back, a final command, may run
// without HYDO_SEED, and the codes and the bytes come from the seed.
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

func syncDir(p string) {
	if d, err := os.Open(filepath.Dir(p)); err == nil {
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
	syncDir(path)
}

func writeSynced(path string, b []byte) {
	os.MkdirAll(filepath.Dir(path), 0o755)
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o644)
	if err != nil {
		return
	}
	f.Write(b)
	f.Sync()
	f.Close()
	syncDir(path)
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
// (A=st.upload_acked+<ms>:cut, hydo explore --reactive-at st.upload_acked@20).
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

func sha12(b []byte) string {
	s := sha256.Sum256(b)
	return hex.EncodeToString(s[:])[:12]
}

// fileBytes is upload n's content: 1 to 64 KiB that the seed and n decide.
func fileBytes(n int) []byte {
	r := rand.New(rand.NewPCG(seed(), uint64(n)*7919+5))
	b := make([]byte, 1024*(1+r.IntN(64)))
	for i := range b {
		b[i] = byte('a' + r.IntN(26))
	}
	copy(b, fmt.Sprintf("hydo upload u%d of seed %d\n", n, seed()))
	return b
}

func code(key string) string { return fmt.Sprintf("%s-%d", key, seed()) }

func title(key string, v int) string { return fmt.Sprintf("%s v%d", code(key), v) }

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

func path(m any, p string) any {
	for _, k := range strings.Split(p, ".") {
		switch x := m.(type) {
		case map[string]any:
			m = x[k]
		case []any:
			i := atoiDef(k, -1)
			if i < 0 || i >= len(x) {
				return nil
			}
			m = x[i]
		default:
			return nil
		}
	}
	return m
}

func pstr(m any, p string) string {
	switch v := path(m, p).(type) {
	case string:
		return v
	case float64:
		return strconv.Itoa(int(v))
	}
	return ""
}

var client = &http.Client{Transport: &http.Transport{DisableKeepAlives: true}}

func do(req *http.Request, timeout time.Duration) answer {
	c := *client
	c.Timeout = timeout
	req.Header.Set("Accept", "application/json")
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

func apiToken() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "token"))
	return strings.TrimSpace(string(b))
}

// call sends a JSON request; auth is "api" (the API token), "admin" (the admin's JWT) or "".
func call(auth, method, p string, body any, timeout time.Duration) answer {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, base+p, rd)
	if err != nil {
		return answer{err: err}
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	switch auth {
	case "api":
		req.Header.Set("Authorization", "Bearer "+apiToken())
	case "admin":
		req.Header.Set("Authorization", "Bearer "+adminJWT(false))
	}
	a := do(req, timeout)
	if auth == "admin" && a.status == 401 {
		// the session ended: sign in again and send once more (a 401 had no effect)
		if rd != nil {
			b, _ := json.Marshal(body)
			req.Body = io.NopCloser(bytes.NewReader(b))
		}
		req.Header.Set("Authorization", "Bearer "+adminJWT(true))
		a = do(req, timeout)
	}
	return a
}

func adminJWT(fresh bool) string {
	p := filepath.Join(stateDir, "jwt")
	if !fresh {
		if b, err := os.ReadFile(p); err == nil && len(b) > 0 {
			return string(b)
		}
	}
	a := call("", "POST", "/admin/login", map[string]any{"email": admin, "password": adminPw}, 30*time.Second)
	t := pstr(a.obj(), "data.token")
	if t == "" {
		t = pstr(a.obj(), "data.accessToken")
	}
	if t != "" {
		os.MkdirAll(stateDir, 0o755)
		os.WriteFile(p, []byte(t), 0o644)
	}
	return t
}

func upload(name string, b []byte, timeout time.Duration) answer {
	var body bytes.Buffer
	mw := multipart.NewWriter(&body)
	fw, _ := mw.CreateFormFile("files", name)
	fw.Write(b)
	mw.Close()
	req, err := http.NewRequest("POST", base+"/api/upload", &body)
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Content-Type", mw.FormDataContentType())
	req.Header.Set("Authorization", "Bearer "+apiToken())
	return do(req, timeout)
}

// ---- the keys' state (on the data disk, so that a recovery boot goes on with it) ----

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

// state: /data/stc/keys/<key> holds "<seq> <value> <documentId>" after each acknowledged write.
func loadState(key string) (int, string, string, bool) {
	b, err := os.ReadFile(filepath.Join(keyDir, "keys", key))
	if err != nil {
		return 0, "", "", false
	}
	f := strings.Fields(string(b))
	if len(f) != 3 {
		return 0, "", "", false
	}
	return atoiDef(f[0], 0), f[1], f[2], true
}

func saveState(key string, seq int, val, doc string) {
	writeSynced(filepath.Join(keyDir, "keys", key), []byte(fmt.Sprintf("%d %s %s", seq, val, doc)))
}

func retire(key string) { os.Remove(filepath.Join(keyDir, "keys", key)) }

func pickKey(r *rand.Rand, ok func(string) bool) (string, int, string, string) {
	ents, _ := os.ReadDir(filepath.Join(keyDir, "keys"))
	var ks []string
	for _, e := range ents {
		if strings.HasPrefix(e.Name(), "a") {
			ks = append(ks, e.Name())
		}
	}
	sort.Strings(ks)
	r.Shuffle(len(ks), func(i, j int) { ks[i], ks[j] = ks[j], ks[i] })
	for _, k := range ks {
		if !lock(k) {
			continue
		}
		if seq, v, d, found := loadState(k); found && ok(v) {
			return k, seq, v, d
		}
		unlock(k)
	}
	return "", 0, "", ""
}

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("cepxu", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", o.id())
}

func finish(o op, oc, why, doc string) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	switch oc {
	case "ack":
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
		if o.kind != "u" {
			saveState(o.key, o.seq, o.val, doc)
		}
	case "failed":
		// a refused write leaves the value; the next write takes the next seq
		if _, v, d, ok := loadState(o.key); ok {
			saveState(o.key, o.seq, v, d)
		}
	case "unknown":
		retire(o.key)
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", o.id())
	if oc == "ack" {
		event("st.write_acked")
		if o.kind == "u" {
			event("st.upload_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "stc: %s: %s: %s\n", o.id(), oc, why)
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

// ---- the workload ----

func split(v string) (int, string) {
	p := strings.SplitN(v, "/", 2)
	if len(p) != 2 {
		return 0, "-"
	}
	return atoiDef(p[0], 0), p[1]
}

func cmPath(doc, action string) string {
	return "/content-manager/collection-types/" + ctype + "/" + doc + "/actions/" + action
}

func runOp(kind string) int {
	r := rng()
	n := cmdID()
	switch kind {
	case "create":
		key := fmt.Sprintf("a%d", n)
		o := op{"c", key, 1, "1/1"}
		begin(o)
		body := map[string]any{"data": map[string]any{"title": title(key, 1), "code": code(key), "body": "the body of " + code(key)}}
		var a answer
		for try := 0; try < 3; try++ {
			a = call("api", "POST", "/api/articles?status=published", body, 30*time.Second)
			if oc, _ := outcome(a); oc != "unknown" {
				break
			}
			time.Sleep(time.Duration(2+3*try) * time.Second)
		}
		oc, why := outcome(a)
		doc := pstr(a.obj(), "data.documentId")
		if oc == "ack" && doc == "" {
			oc, why = "unknown", "no documentId: "+a.text()
		}
		finish(o, oc, why, doc)
	case "draft", "update", "publish", "unpublish", "delete":
		key, seq, v, doc := pickKey(r, func(v string) bool { return v != "x" })
		if key == "" {
			return 0
		}
		defer unlock(key)
		d, p := split(v)
		var o op
		var a answer
		switch kind {
		case "draft", "update":
			nd := d + 1
			np := p
			st := "draft"
			if kind == "update" {
				np, st = strconv.Itoa(nd), "published"
			}
			o = op{"e", key, seq + 1, fmt.Sprintf("%d/%s", nd, np)}
			begin(o)
			a = call("api", "PUT", "/api/articles/"+doc+"?status="+st, map[string]any{"data": map[string]any{"title": title(key, nd)}}, 30*time.Second)
		case "publish":
			o = op{"p", key, seq + 1, fmt.Sprintf("%d/%d", d, d)}
			begin(o)
			a = call("admin", "POST", cmPath(doc, "publish"), map[string]any{}, 30*time.Second)
		case "unpublish":
			o = op{"p", key, seq + 1, fmt.Sprintf("%d/-", d)}
			begin(o)
			a = call("admin", "POST", cmPath(doc, "unpublish"), map[string]any{}, 30*time.Second)
		case "delete":
			o = op{"x", key, seq + 1, "x"}
			begin(o)
			a = call("api", "DELETE", "/api/articles/"+doc, nil, 30*time.Second)
		}
		oc, why := outcome(a)
		finish(o, oc, why, doc)
	case "upload":
		key := fmt.Sprintf("u%d", n)
		b := fileBytes(n)
		o := op{"u", key, 1, sha12(b)}
		begin(o)
		a := upload(key+".txt", b, 60*time.Second)
		oc, why := outcome(a)
		if oc == "ack" {
			var l []map[string]any
			json.Unmarshal(a.body, &l)
			if len(l) != 1 {
				oc, why = "unknown", "no file: "+a.text()
			} else {
				appendSynced(filepath.Join(keyDir, "uploads"), fmt.Sprintf("%s %s %s", key, pstr(l[0], "id"), pstr(l[0], "url")))
			}
		}
		finish(o, oc, why, "")
	case "hot", "hotpub":
		// h1 or h2 from several commands at once: a new title published, or a publish of the draft
		h := fmt.Sprintf("h%d", 1+r.IntN(2))
		doc := ""
		for _, l := range readLines(filepath.Join(keyDir, "hot")) {
			if f := strings.Fields(l); len(f) == 2 && f[0] == h {
				doc = f[1]
			}
		}
		if doc == "" {
			return 0
		}
		var a answer
		if kind == "hot" {
			a = call("api", "PUT", "/api/articles/"+doc+"?status=published", map[string]any{"data": map[string]any{"title": fmt.Sprintf("%s c%d", code(h), n)}}, 30*time.Second)
		} else {
			a = call("admin", "POST", cmPath(doc, "publish"), map[string]any{}, 30*time.Second)
		}
		oc, why := outcome(a)
		appendSynced(filepath.Join(keyDir, "hotlog"), fmt.Sprintf("%s %s c%d %s", h, kind, n, oc))
		if oc != "ack" {
			fmt.Fprintf(os.Stderr, "stc: %s %s: %s: %s\n", kind, h, oc, why)
		}
	default:
		fmt.Fprintln(os.Stderr, "stc: no such operation:", kind)
		return 2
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
		a := call("api", "GET", "/api/articles?pagination[pageSize]=1", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type row struct{ id, doc, title, code, status string }

// listRows lists every article version of a status (draft or published), page by page.
func listRows(status string) ([]row, bool) {
	var out []row
	for page := 1; page < 100; page++ {
		a := call("api", "GET", fmt.Sprintf("/api/articles?status=%s&pagination[page]=%d&pagination[pageSize]=100&sort=id", status, page), nil, 30*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("list:", a.text())
			return nil, false
		}
		m := a.obj()
		l, _ := m["data"].([]any)
		for _, x := range l {
			out = append(out, row{pstr(x, "id"), pstr(x, "documentId"), pstr(x, "title"), pstr(x, "code"), status})
		}
		if page >= atoiDef(pstr(m, "meta.pagination.pageCount"), 1) {
			break
		}
	}
	return out, true
}

// version gives the version in a title "<code> v<k>".
func version(t string) string {
	if i := strings.LastIndex(t, " v"); i >= 0 {
		return t[i+2:]
	}
	return "?"
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Strapi did not answer within 300 s of the heal")
		return 0
	}
	drafts, ok1 := listRows("draft")
	pubs, ok2 := listRows("published")
	if !ok1 || !ok2 {
		fmt.Println("no read-back: the lists did not answer")
		return 0
	}
	dOf := map[string][]row{}
	pOf := map[string][]row{}
	for _, x := range drafts {
		dOf[x.code] = append(dOf[x.code], x)
	}
	for _, x := range pubs {
		pOf[x.code] = append(pOf[x.code], x)
	}
	files := map[string][2]string{}
	for _, l := range readLines(filepath.Join(keyDir, "uploads")) {
		if f := strings.Fields(l); len(f) == 3 {
			files[f[0]] = [2]string{f[1], f[2]}
		}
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
						it += ";f=0;e=" + enc("the value is "+v)
					}
				}
			case "failed":
				it += ";s=fail;e=refused"
			default:
				it += ";s=info"
			}
			ids, items = append(ids, o.id()), append(items, it)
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
	for _, k := range keys {
		v := ""
		switch {
		case strings.HasPrefix(k, "a"):
			ds, ps := dOf[code(k)], pOf[code(k)]
			switch {
			case len(ds) == 0 && len(ps) == 0:
				v = "x"
			case len(ds) != 1 || len(ps) > 1:
				v = fmt.Sprintf("dup%d.%d", len(ds), len(ps))
				say("%s: %d drafts and %d published versions", k, len(ds), len(ps))
			case len(ps) == 0:
				v = version(ds[0].title) + "/-"
			default:
				v = version(ds[0].title) + "/" + version(ps[0].title)
			}
			judge(k, by[k], v, "x")
		case strings.HasPrefix(k, "u"):
			f, ok := files[k]
			switch {
			case !ok:
				// an upload whose answer was not certain: no file to read; not judged
			default:
				a := call("", "GET", f[1], nil, 60*time.Second)
				switch {
				case a.err != nil || a.status >= 500:
				case a.status == 200:
					v = sha12(a.body)
					if v != by[k][0].val {
						v = fmt.Sprintf("bytes%d", len(a.body))
					}
				default:
					v = fmt.Sprintf("http%d", a.status)
				}
				if v != "" && v != by[k][0].val {
					say("%s: %s answers %s (the upload had %d bytes)", k, f[1], v, len(fileBytes(atoiDef(k[1:], 0))))
				}
			}
			judge(k, by[k], v, "-")
		}
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
	return 0
}

// ---- the checks ----

// checkVersions: Strapi keeps a document as one draft row and at most one published row per
// locale. Every document must have exactly one draft and at most one published version, and no
// two documents share a code (the attribute has `unique: true`).
func checkVersions() int {
	drafts, ok1 := listRows("draft")
	pubs, ok2 := listRows("published")
	if !ok1 || !ok2 {
		fmt.Println("the lists did not answer")
		return 2
	}
	var bad []string
	count := func(rs []row, what string, max int) {
		byDoc := map[string]int{}
		byCode := map[string]map[string]bool{}
		for _, x := range rs {
			byDoc[x.doc]++
			if byCode[x.code] == nil {
				byCode[x.code] = map[string]bool{}
			}
			byCode[x.code][x.doc] = true
		}
		for d, n := range byDoc {
			if n > max {
				bad = append(bad, fmt.Sprintf("document %s has %d %s versions", d, n, what))
			}
		}
		for c, ds := range byCode {
			if c != "" && len(ds) > 1 {
				bad = append(bad, fmt.Sprintf("code %s: %d documents (%s)", c, len(ds), what))
			}
		}
	}
	count(drafts, "draft", 1)
	count(pubs, "published", 1)
	pubDocs := map[string]bool{}
	for _, x := range pubs {
		pubDocs[x.doc] = true
	}
	draftDocs := map[string]bool{}
	for _, x := range drafts {
		draftDocs[x.doc] = true
	}
	for d := range pubDocs {
		if !draftDocs[d] {
			bad = append(bad, fmt.Sprintf("document %s is published without a draft", d))
		}
	}
	sort.Strings(bad)
	if len(bad) == 0 {
		fmt.Printf("versions: %d drafts, %d published, one of each per document at most\n", len(drafts), len(pubs))
		return 0
	}
	for i, b := range bad {
		if i < 15 {
			fmt.Println(b)
		}
	}
	fmt.Printf("versions: %d documents or codes break the one-draft, one-published rule\n", len(bad))
	return 1
}

func checkServes() int {
	c := fmt.Sprintf("serves-%d-%d", seed(), time.Now().UnixNano())
	a := call("api", "POST", "/api/articles?status=published", map[string]any{"data": map[string]any{"title": c, "code": c}}, 20*time.Second)
	doc := pstr(a.obj(), "data.documentId")
	if a.status != 200 && a.status != 201 || doc == "" {
		fmt.Println("serves: create:", a.text())
		return 1
	}
	b := call("api", "GET", "/api/articles/"+doc, nil, 20*time.Second)
	if b.status != 200 {
		fmt.Println("serves: read:", b.text())
		return 1
	}
	return 0
}

func cmdReady() int {
	req, _ := http.NewRequest("GET", base+"/_health", nil)
	a := do(req, 4*time.Second)
	if a.err == nil && a.status == 204 {
		return 0
	}
	return 1
}

// cmdInit: the first admin (or a sign-in when it exists), a full-access API token, and the
// articles h1 and h2.
func cmdInit() int {
	deadline := time.Now().Add(600 * time.Second)
	for cmdReady() != 0 {
		if time.Now().After(deadline) {
			fmt.Println("Strapi did not answer /_health within 600 s")
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	if _, err := os.Stat(filepath.Join(keyDir, "seed")); err != nil {
		writeSynced(filepath.Join(keyDir, "seed"), []byte(os.Getenv("HYDO_SEED")+"\n"))
	}
	if apiToken() == "" {
		a := call("", "POST", "/admin/register-admin", map[string]any{"firstname": "Hydo", "lastname": "Admin", "email": admin, "password": adminPw}, 60*time.Second)
		if a.status != 200 && a.status != 201 {
			fmt.Println("register-admin:", a.text())
		}
		a = call("admin", "POST", "/admin/api-tokens", map[string]any{"name": "hydo", "description": "the test client", "type": "full-access", "lifespan": nil}, 60*time.Second)
		t := pstr(a.obj(), "data.accessKey")
		if t == "" {
			fmt.Println("api-tokens:", a.text())
			return 1
		}
		writeSynced(filepath.Join(keyDir, "token"), []byte(t+"\n"))
	}
	if len(readLines(filepath.Join(keyDir, "hot"))) < 2 {
		for _, h := range []string{"h1", "h2"} {
			a := call("api", "POST", "/api/articles?status=published", map[string]any{"data": map[string]any{"title": code(h) + " c0", "code": code(h)}}, 60*time.Second)
			doc := pstr(a.obj(), "data.documentId")
			if doc == "" {
				fmt.Println("init:", a.text())
				return 1
			}
			appendSynced(filepath.Join(keyDir, "hot"), h+" "+doc)
		}
	}
	fmt.Println("init: the admin, the API token, h1 and h2")
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: stc ready|init|op|readback|check|api ...")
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
		case "versions":
			rc = checkVersions()
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "api":
		var body any
		if len(os.Args) > 4 {
			json.Unmarshal([]byte(os.Args[4]), &body)
		}
		auth := envDef("STC_AUTH", "api")
		fmt.Println(call(auth, os.Args[2], os.Args[3], body, 30*time.Second).text())
	default:
		rc = 2
	}
	os.Exit(rc)
}
