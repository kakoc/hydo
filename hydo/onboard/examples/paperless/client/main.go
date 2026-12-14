// plc is the test client of the Paperless-ngx example: the setup, the workload's uploads and
// edits through Paperless's REST API, the read-back and the final checks.
//
//	plc ready             Paperless answers /api/documents/ (with the admin's password)
//	plc init              two tags; the admin comes from PAPERLESS_ADMIN_USER
//	plc op <kind>         one write of the history w; the composer's HYDO_* variables drive it
//	plc readback          the final: of the messages check: each write's effect, read back
//	plc check serves      Paperless takes and consumes a new document
//	plc api <METHOD> <path> [<json>]   one request (for a look by hand)
//
// Paperless listens on 10.89.0.13:8000; the client signs in with HTTP basic authentication.
//
// A document is a register: its key is d<n>, where n is the command that uploaded it, its title
// is the key, and its bytes are a small text file that the seed of the command that uploads it decides (text needs
// no OCR). Its value is the first 12 hex digits of the bytes' sha256 while it is a live document,
// "t" while it is in the trash. Its tags are the register g<n> ("0", "a", "b" or "ab"); each note
// is a key of its own, n<cmd>, whose value names the document. The history w (a messages check)
// has one id per write, <letter>.<key>.<seq>.<value>:
//
//	upload   i  POST /api/documents/post_document/ of new bytes, with the title; an answer that is
//	            not certain is sent again with the same bytes, at most 3 times. Its 200 (a task's
//	            id) acknowledges: Paperless accepted the document and consumes it in the background
//	tag      g  PATCH /api/documents/<id>/ with a new set of tags
//	note     n  POST /api/documents/<id>/notes/
//	trash    x  DELETE /api/documents/<id>/ (into the trash)
//	restore  r  POST /api/trash/ {action: restore}
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. The edits need the document's id, which exists only after the
// consumption: the upload waits up to 40 s for it.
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
	base     = "http://10.89.0.13:8000"
	stateDir = "/tmp/plc"
	keyDir   = "/data/plc"
	user     = "admin"
	password = "hydo-admin-1"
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

func writeSynced(path string, b []byte) error {
	os.MkdirAll(filepath.Dir(path), 0o755)
	f, err := os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o644)
	if err != nil {
		return err
	}
	f.Write(b)
	f.Sync()
	f.Close()
	if d, err := os.Open(filepath.Dir(path)); err == nil {
		syscall.Fsync(int(d.Fd()))
		d.Close()
	}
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
// (A=pl.upload_acked+<ms>:cut, hydo explore --reactive-at pl.upload_acked@20).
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

// ---- the documents' bytes ----

var words = strings.Fields("invoice receipt contract letter statement policy order payment tax " +
	"insurance bank account delivery notice reminder offer quote salary rent energy water")

// docText is the text file of document n: its words come from the command's seed and n, so a
// second try of the same command makes the same bytes (the read-back uses the synced sums).
func docText(n int) []byte {
	r := rand.New(rand.NewPCG(seed(), uint64(n)*7919+3))
	var b strings.Builder
	fmt.Fprintf(&b, "Document d%d of seed %d\n", n, seed())
	for i, m := 0, 20+r.IntN(200); i < m; i++ {
		b.WriteString(words[r.IntN(len(words))])
		if i%12 == 11 {
			b.WriteString("\n")
		} else {
			b.WriteString(" ")
		}
	}
	b.WriteString("\n")
	return []byte(b.String())
}

func sha256hex(b []byte) string {
	s := sha256.Sum256(b)
	return hex.EncodeToString(s[:])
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

func do(req *http.Request, timeout time.Duration) answer {
	c := *client
	c.Timeout = timeout
	req.SetBasicAuth(user, password)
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

func api(method, path string, body any, timeout time.Duration) answer {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, err := http.NewRequest(method, base+"/api/"+path, rd)
	if err != nil {
		return answer{err: err}
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	return do(req, timeout)
}

func postDocument(title string, b []byte, timeout time.Duration) answer {
	var body bytes.Buffer
	mw := multipart.NewWriter(&body)
	mw.WriteField("title", title)
	fw, _ := mw.CreateFormFile("document", title+".txt")
	fw.Write(b)
	mw.Close()
	req, err := http.NewRequest("POST", base+"/api/documents/post_document/", &body)
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Content-Type", mw.FormDataContentType())
	return do(req, timeout)
}

func tags() []string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "tags"))
	return strings.Fields(string(b))
}

// docByTitle finds the id of the live document with this title ("" when there is none or more).
func docByTitle(title string) string {
	a := api("GET", "documents/?page_size=5&title__iexact="+url.QueryEscape(title), nil, 20*time.Second)
	rs, _ := a.obj()["results"].([]any)
	if a.status != 200 || len(rs) != 1 {
		return ""
	}
	m, _ := rs[0].(map[string]any)
	return num(m, "id")
}

// ---- the keys' state ----

// keyState is the client's view of a document: the last write's seq and value, the document's
// id ("-" while it is not known), the tags' seq and value, and the 12 hex digits of its bytes.
type keyState struct {
	seq  int
	val  string
	id   string
	gseq int
	gval string
	h    string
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
	if len(f) != 6 {
		return keyState{}, false
	}
	return keyState{atoiDef(f[0], 0), f[1], f[2], atoiDef(f[3], 0), f[4], f[5]}, true
}

func saveState(key string, s keyState) {
	os.MkdirAll(filepath.Join(stateDir, "keys"), 0o755)
	os.WriteFile(filepath.Join(stateDir, "keys", key),
		[]byte(fmt.Sprintf("%d %s %s %d %s %s", s.seq, s.val, s.id, s.gseq, s.gval, s.h)), 0o644)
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
				if s2.id == "-" {
					// the upload did not see its document in time: look again
					if id := docByTitle(k); id != "" {
						s2.id = id
						saveState(k, s2)
					} else {
						unlock(k)
						continue
					}
				}
				return k, s2
			}
			unlock(k)
		}
	}
	return "", keyState{}
}

func live(s keyState) bool { return s.val != "t" && s.val != "-" }

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("ignxr", p[0]) {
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
		if before.h != "" {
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
			event("pl.upload_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "plc: %s: %s: %s\n", o.id(), oc, why)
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

func tagLabel(ids []string) string {
	ts := tags()
	l := ""
	for i, name := range []string{"a", "b"} {
		for _, id := range ids {
			if i < len(ts) && id == ts[i] {
				l += name
			}
		}
	}
	if l == "" {
		return "0"
	}
	return l
}

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	switch kind {
	case "upload":
		b := docText(c)
		h := sha256hex(b)
		k := fmt.Sprintf("d%d", c)
		lock(k)
		defer unlock(k)
		appendSynced(filepath.Join(keyDir, "sums"), k+" "+h)
		o := op{"i", k, 1, h[:12]}
		begin(o)
		var oc, why string
		for try := 1; try <= 3; try++ {
			a := postDocument(k, b, 30*time.Second)
			oc, why = outcome(a)
			if oc == "ack" {
				// the task's id, for the read-back's look at a document that never came
				appendSynced(filepath.Join(keyDir, "tasks"), k+" "+strings.Trim(string(a.body), "\" \n"))
			}
			if oc != "unknown" {
				break
			}
			fmt.Fprintf(os.Stderr, "plc: %s: try %d: %s\n", k, try, why)
			time.Sleep(2 * time.Second)
		}
		// the edits need the document's id: wait for the consumption, at most 40 s
		id := "-"
		if oc == "ack" {
			for end := time.Now().Add(40 * time.Second); time.Now().Before(end); time.Sleep(2 * time.Second) {
				if x := docByTitle(k); x != "" {
					id = x
					break
				}
			}
		}
		finish(o, oc, why, k, keyState{1, h[:12], id, 0, "0", h[:12]}, keyState{})
	case "tag":
		k, st := pickKey(r, live)
		if k == "" {
			return 0
		}
		defer unlock(k)
		ts := tags()
		labels := []string{"0", "a", "b", "ab"}
		l := labels[r.IntN(4)]
		if l == st.gval {
			l = labels[(r.IntN(3)+1+indexOf(labels, l))%4]
		}
		set := []int{}
		for i, name := range []string{"a", "b"} {
			if strings.Contains(l, name) && i < len(ts) {
				set = append(set, atoiDef(ts[i], 0))
			}
		}
		after := st
		after.gseq++
		after.gval = l
		o := op{"g", "g" + strings.TrimPrefix(k, "d"), after.gseq, l}
		begin(o)
		a := api("PATCH", "documents/"+st.id+"/", map[string]any{"tags": set}, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, k, after, st)
	case "note":
		k, st := pickKey(r, live)
		if k == "" {
			return 0
		}
		defer unlock(k)
		o := op{"n", fmt.Sprintf("n%d", c), 1, k}
		begin(o)
		a := api("POST", "documents/"+st.id+"/notes/", map[string]any{"note": fmt.Sprintf("note n%d", c)}, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, "", st, keyState{})
		if oc == "unknown" {
			retire(k)
		}
	case "trash", "restore":
		want := live
		if kind == "restore" {
			want = func(s keyState) bool { return s.val == "t" }
		}
		k, st := pickKey(r, want)
		if k == "" {
			return 0
		}
		defer unlock(k)
		after := st
		after.seq++
		var a answer
		var o op
		if kind == "trash" {
			o = op{"x", k, after.seq, "t"}
			begin(o)
			a = api("DELETE", "documents/"+st.id+"/", nil, 30*time.Second)
		} else {
			o = op{"r", k, after.seq, st.h}
			begin(o)
			a = api("POST", "trash/", map[string]any{"action": "restore", "documents": []int{atoiDef(st.id, 0)}}, 30*time.Second)
		}
		after.val = o.val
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
		a := api("GET", "documents/?page_size=1", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type doc struct {
	id      string
	trashed bool
	tags    []string
}

// listDocs lists every live document and every document in the trash, by title.
func listDocs() (map[string][]doc, bool) {
	out := map[string][]doc{}
	for _, src := range []string{"documents/?page_size=100&ordering=id", "trash/?page_size=100"} {
		next := base + "/api/" + src
		for next != "" {
			req, _ := http.NewRequest("GET", next, nil)
			a := do(req, 30*time.Second)
			if a.err != nil || a.status != 200 {
				fmt.Println("list:", a.text())
				return nil, false
			}
			m := a.obj()
			rs, _ := m["results"].([]any)
			for _, x := range rs {
				d, _ := x.(map[string]any)
				var ts []string
				tl, _ := d["tags"].([]any)
				for _, t := range tl {
					if f, ok := t.(float64); ok {
						ts = append(ts, strconv.Itoa(int(f)))
					}
				}
				t := str(d, "title")
				out[t] = append(out[t], doc{num(d, "id"), strings.HasPrefix(src, "trash"), ts})
			}
			next, _ = m["next"].(string)
			// the API's next link names the host it was asked by: keep ours
			if i := strings.Index(next, "/api/"); i >= 0 {
				next = base + next[i:]
			}
		}
	}
	return out, true
}

// original reads a document's original file: the 12 hex digits of its sha256, "nofile" when
// Paperless does not give it, "?" when Paperless did not answer.
func original(id string) string {
	req, _ := http.NewRequest("GET", base+"/api/documents/"+id+"/download/?original=true", nil)
	a := do(req, 60*time.Second)
	switch {
	case a.err != nil:
		return "?"
	case a.status == 200:
		return sha256hex(a.body)[:12]
	case a.status == 502 || a.status == 503 || a.status == 504:
		return "?"
	}
	return "nofile"
}

// lookMissing writes to the console (the read-back's own output is not kept) what Paperless says
// about the task of an accepted upload that is no document, and what waits in the scratch
// directory, which the services share on the data disk.
func lookMissing(k string) {
	task := ""
	for _, l := range readLines(filepath.Join(keyDir, "tasks")) {
		if f := strings.Fields(l); len(f) == 2 && f[0] == k {
			task = f[1]
		}
	}
	st := "no task id"
	if task != "" {
		a := api("GET", "tasks/?task_id="+url.QueryEscape(task), nil, 20*time.Second)
		st = a.text()
	}
	var waiting []string
	filepath.WalkDir("/data/pl/scratch", func(p string, d os.DirEntry, err error) error {
		if err == nil && !d.IsDir() && strings.HasPrefix(d.Name(), k+".") {
			waiting = append(waiting, p)
		}
		return nil
	})
	consoleLine(fmt.Sprintf("plc: readback: %s: no document; task %s: %s; in the scratch directory: %v", k, task, st, waiting))
}

func consoleLine(s string) {
	if f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0); err == nil {
		fmt.Fprintln(f, s)
		f.Close()
	}
}

func notesOf(id string) (map[string]bool, bool) {
	a := api("GET", "documents/"+id+"/notes/", nil, 30*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, false
	}
	var ns []map[string]any
	if json.Unmarshal(a.body, &ns) != nil {
		// a paginated answer
		rs, _ := a.obj()["results"].([]any)
		for _, x := range rs {
			m, _ := x.(map[string]any)
			ns = append(ns, m)
		}
	}
	out := map[string]bool{}
	for _, n := range ns {
		out[strings.TrimPrefix(str(n, "note"), "note ")] = true
	}
	return out, true
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Paperless did not answer /api/documents/ within 300 s of the heal")
		return 0
	}
	sums := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "sums")) {
		if f := strings.Fields(l); len(f) == 2 {
			sums[f[0]] = f[1]
		}
	}
	// the consumption runs in the background: wait (at most 420 s) until every accepted upload
	// is a document
	var docs map[string][]doc
	for end := time.Now().Add(420 * time.Second); ; time.Sleep(5 * time.Second) {
		d, ok := listDocs()
		if ok {
			docs = d
			missing := 0
			for k, ops := range by {
				if strings.HasPrefix(k, "d") && oc[ops[0].id()] == "ack" && len(docs[k]) == 0 {
					missing++
				}
			}
			if missing == 0 {
				break
			}
			if time.Now().After(end) {
				fmt.Printf("%d accepted uploads are no document after 420 s\n", missing)
				break
			}
		} else if time.Now().After(end) {
			fmt.Println("no read-back: the document lists did not answer")
			return 0
		}
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	cur := map[string]string{}
	curDoc := map[string]doc{}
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
						it += ";f=0;e=" + enc("the document is "+v)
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
		if !strings.HasPrefix(k, "d") {
			continue
		}
		h := sums[k]
		ds := docs[k]
		v := ""
		switch {
		case h == "":
			say("%s: no checksum recorded", k)
		case len(ds) == 0:
			v = "-"
			lookMissing(k)
		case len(ds) > 1:
			v = fmt.Sprintf("dup%d", len(ds))
			say("%s: %d documents hold it", k, len(ds))
		case ds[0].trashed:
			v = "t"
			curDoc[k] = ds[0]
		default:
			curDoc[k] = ds[0]
			got := original(ds[0].id)
			switch got {
			case "?":
			case h[:12]:
				v = got
			default:
				v = "file" + got
			}
		}
		cur[k] = v
		judge(k, by[k], v, "-")
	}
	isLive := func(dk string) bool { return cur[dk] != "" && cur[dk] == sums[dk][:min(12, len(sums[dk]))] }
	notes := map[string]map[string]bool{}
	for _, k := range keys {
		switch {
		case strings.HasPrefix(k, "g"):
			dk := "d" + strings.TrimPrefix(k, "g")
			v := ""
			if isLive(dk) {
				v = tagLabel(curDoc[dk].tags)
			}
			judge(k, by[k], v, "0")
		case strings.HasPrefix(k, "n"):
			dk := by[k][0].val
			v := ""
			if isLive(dk) {
				if _, ok := notes[dk]; !ok {
					notes[dk], _ = notesOf(curDoc[dk].id)
				}
				if ns := notes[dk]; ns != nil {
					v = "-"
					if ns[k] {
						v = dk
					}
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

// ---- the checks, the setup ----

// checkServes: a document titled "serves" exists; when none does, upload one.
func checkServes() int {
	// every poll that finds none uploads new bytes (each command has its own seed), so more
	// than one document can hold the title: one is enough
	a := api("GET", "documents/?page_size=1&title__iexact=serves", nil, 20*time.Second)
	if n, _ := a.obj()["count"].(float64); a.status == 200 && n >= 1 {
		return 0
	}
	a = postDocument("serves", docText(1000000), 30*time.Second)
	fmt.Println("serves: not consumed yet; post_document:", a.text())
	return 1
}

func cmdReady() int {
	// /api/ itself redirects to the schema's page, which answers 406 to JSON
	req, _ := http.NewRequest("GET", base+"/api/documents/?page_size=1", nil)
	a := do(req, 4*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func cmdInit() int {
	deadline := time.Now().Add(600 * time.Second)
	for cmdReady() != 0 {
		if time.Now().After(deadline) {
			fmt.Println("Paperless did not answer /api/documents/ within 600 s")
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	var ids []string
	for _, name := range []string{"tax", "home"} {
		a := api("POST", "tags/", map[string]any{"name": name, "matching_algorithm": 0}, 30*time.Second)
		id := num(a.obj(), "id")
		if id == "" {
			fmt.Println("tags:", a.text())
			return 1
		}
		ids = append(ids, id)
	}
	if err := writeSynced(filepath.Join(keyDir, "tags"), []byte(strings.Join(ids, " ")+"\n")); err != nil {
		fmt.Println(err)
		return 1
	}
	fmt.Println("tags:", strings.Join(ids, " "))
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: plc ready|init|op|readback|check|api ...")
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
