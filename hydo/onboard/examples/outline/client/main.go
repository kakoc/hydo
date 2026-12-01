// olc is the test client of the Outline example: the workspace's setup, the workload's writes
// through Outline's API, the read-back and the final checks. It sends each request once,
// without retries.
//
//	olc ready             Outline answers /_health
//	olc init              create the workspace, its first admin, an API key and two collections
//	olc op <kind>         one write of the history w; the composer's HYDO_* variables drive it
//	olc read              a read of one document (anytime_read), logged only
//	olc readback          the final: of the messages check: each write's effect, read back
//	olc check <rule>      one check: revisions, search, serves
//	olc api <method> [<json>]   one request (for a look by hand)
//
// Outline listens on 10.89.0.13:3000. The setup calls installation.create, which creates the
// workspace and its admin and signs the admin in with a cookie, then creates an API key with
// that cookie (and Outline's CSRF token). The key is kept in /data/olc/key, synced, so that the
// read-back after a power cut has it.
//
// A document is a register: its key is d<cmd> (its title), its value the tag w<cmd> of the write
// that last set its text, or "-" when the document is deleted. The text of a document is
// "<tag>" and a line of filler. The history w (a messages check): writes, one id each:
// <letter>.<key>.<seq>.<value>.
//
//	create   i  documents.create of a new document, published into a collection
//	update   u  documents.update of a live document's text
//	delete   d  documents.delete of a live document (into the trash)
//	restore  r  documents.restore of a deleted document
//	upload   a  attachments.create and the upload of 2 to 64 KiB to /api/files.create; the value
//	            is the first 12 hex digits of the bytes' sha256
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 200 acknowledges; a 4xx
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
	"net/http/cookiejar"
	"net/url"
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
	base     = "http://10.89.0.13:3000"
	stateDir = "/tmp/olc"
	keyDir   = "/data/olc"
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
// (A=ol.write_acked+<ms>:powerloss-outline, hydo explore --reactive-at ol.write_acked@20); an
// acknowledged upload also writes ol.upload_acked.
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

func (a answer) json() map[string]any {
	var m map[string]any
	json.Unmarshal(a.body, &m)
	return m
}

func apiKey() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "key"))
	return strings.TrimSpace(string(b))
}

var client = &http.Client{Transport: &http.Transport{DisableKeepAlives: true}}

func do(req *http.Request, timeout time.Duration) answer {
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

func api(method string, body any, timeout time.Duration) answer {
	b, _ := json.Marshal(body)
	req, err := http.NewRequest("POST", base+"/api/"+method, bytes.NewReader(b))
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Authorization", "Bearer "+apiKey())
	return do(req, timeout)
}

func data(a answer) map[string]any {
	d, _ := a.json()["data"].(map[string]any)
	return d
}

func str(m map[string]any, k string) string {
	s, _ := m[k].(string)
	return s
}

// ---- the keys' state ----

type keyState struct {
	seq int
	val string
	id  string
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
	if len(f) != 3 {
		return keyState{}, false
	}
	return keyState{atoiDef(f[0], 0), f[1], f[2]}, true
}

func saveState(key string, s keyState) {
	os.MkdirAll(filepath.Join(stateDir, "keys"), 0o755)
	os.WriteFile(filepath.Join(stateDir, "keys", key), []byte(fmt.Sprintf("%d %s %s", s.seq, s.val, s.id)), 0o644)
}

func retire(key string) { os.Remove(filepath.Join(stateDir, "keys", key)) }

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

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("iudra", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", o.id())
}

func finish(o op, oc, why string, before keyState, hadBefore bool, docID string) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	switch oc {
	case "ack":
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
		if o.kind != "a" {
			saveState(o.key, keyState{o.seq, o.val, docID})
		} else {
			appendLine(filepath.Join(stateDir, "attachments"), o.key+" "+docID)
		}
	case "failed":
		if hadBefore {
			saveState(o.key, before)
		}
	default:
		retire(o.key)
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", o.id())
	if oc == "ack" {
		event("ol.write_acked")
		if o.kind == "a" {
			event("ol.upload_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "olc: %s: %s: %s\n", o.id(), oc, why)
	}
}

func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status == 200:
		return "ack", ""
	case a.status >= 400 && a.status < 500 && a.status != 408 && a.status != 429:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

func collections() []string {
	return readLines(filepath.Join(keyDir, "collections"))
}

func docText(tag string, r *rand.Rand) string {
	words := []string{"alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"}
	var b strings.Builder
	b.WriteString(tag + "\n\n")
	for i := 0; i < 20+r.IntN(40); i++ {
		b.WriteString(words[r.IntN(len(words))] + " ")
	}
	return b.String()
}

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	val := fmt.Sprintf("w%d", c)
	switch kind {
	case "create":
		cs := collections()
		if len(cs) == 0 {
			return 0
		}
		o := op{"i", fmt.Sprintf("d%d", c), 1, val}
		lock(o.key)
		defer unlock(o.key)
		begin(o)
		a := api("documents.create", map[string]any{"title": o.key, "text": docText(val, r),
			"collectionId": cs[r.IntN(len(cs))], "publish": true}, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, keyState{}, false, str(data(a), "id"))
	case "update":
		k, st := pickKey(r, "live")
		if k == "" {
			return 0
		}
		defer unlock(k)
		o := op{"u", k, st.seq + 1, val}
		begin(o)
		a := api("documents.update", map[string]any{"id": st.id, "text": docText(val, r)}, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, st, true, st.id)
	case "delete":
		k, st := pickKey(r, "live")
		if k == "" {
			return 0
		}
		defer unlock(k)
		o := op{"d", k, st.seq + 1, "-"}
		begin(o)
		a := api("documents.delete", map[string]any{"id": st.id}, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, st, true, st.id)
	case "restore":
		if envDef("OLC_RESTORE", "yes") == "no" {
			return 0
		}
		k, st := pickKey(r, "dead")
		if k == "" {
			return 0
		}
		defer unlock(k)
		o := op{"r", k, st.seq + 1, st.val}
		// the restored document has the text it had before its delete: its value is the tag
		// before the delete, kept in the state's history
		prev := prevVal(k)
		o.val = prev
		begin(o)
		a := api("documents.restore", map[string]any{"id": st.id}, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, why, st, true, st.id)
	case "upload":
		return upload(r)
	default:
		return 2
	}
	return 0
}

// prevVal is the value of a deleted key before its delete: the last acknowledged write of it
// that set a tag.
func prevVal(k string) string {
	by, oc := opsByKey()
	v := "-"
	for _, o := range by[k] {
		if oc[o.id()] == "ack" && o.val != "-" {
			v = o.val
		}
	}
	return v
}

func upload(r *rand.Rand) int {
	c := cmdID()
	k, st := pickKey(r, "live")
	if k == "" {
		return 0
	}
	defer unlock(k)
	n := 2048 + r.IntN(62*1024)
	buf := make([]byte, n)
	for i := range buf {
		buf[i] = byte(r.IntN(256))
	}
	h := sha256.Sum256(buf)
	o := op{"a", fmt.Sprintf("a%d", c), 1, hex.EncodeToString(h[:])[:12]}
	begin(o)
	a := api("attachments.create", map[string]any{"name": o.key + ".bin", "contentType": "application/octet-stream",
		"size": n, "preset": "documentAttachment", "documentId": st.id}, 30*time.Second)
	if a.err != nil || a.status != 200 {
		oc, why := outcome(a)
		finish(o, oc, why, keyState{}, false, "")
		return 0
	}
	d := data(a)
	att, _ := d["attachment"].(map[string]any)
	form, _ := d["form"].(map[string]any)
	up := str(d, "uploadUrl")
	var body bytes.Buffer
	mw := multipart.NewWriter(&body)
	fks := make([]string, 0, len(form))
	for fk := range form {
		fks = append(fks, fk)
	}
	sort.Strings(fks)
	for _, fk := range fks {
		mw.WriteField(fk, fmt.Sprint(form[fk]))
	}
	fw, _ := mw.CreateFormFile("file", o.key+".bin")
	fw.Write(buf)
	mw.Close()
	if strings.HasPrefix(up, "/") {
		up = base + up
	}
	req, err := http.NewRequest("POST", up, &body)
	if err != nil {
		finish(o, "failed", err.Error(), keyState{}, false, "")
		return 0
	}
	req.Header.Set("Content-Type", mw.FormDataContentType())
	req.Header.Set("Authorization", "Bearer "+apiKey())
	a2 := do(req, 30*time.Second)
	oc, why := outcome(a2)
	finish(o, oc, why, keyState{}, false, str(att, "id"))
	return 0
}

// read reads one document by its id, logged only.
func read() int {
	r := rng()
	ents, _ := os.ReadDir(filepath.Join(stateDir, "keys"))
	if len(ents) == 0 {
		return 0
	}
	k := ents[r.IntN(len(ents))].Name()
	st, ok := loadState(k)
	if !ok {
		return 0
	}
	a := api("documents.info", map[string]any{"id": st.id}, 10*time.Second)
	fmt.Printf("read %s (%s): %s\n", k, st.val, tagOf(str(data(a), "text")))
	return 0
}

// tagOf is a text's tag: its first word w<digits> (a revision's text starts with the title as a
// heading, a document's with the tag).
func tagOf(text string) string {
	if m := tagRe.FindString(text); m != "" {
		return m
	}
	return "none"
}

var tagRe = regexp.MustCompile(`\bw[0-9]+\b`)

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
		a := api("auth.info", map[string]any{}, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type docInfo struct {
	id, title, text string
	deleted         bool
}

// allDocs lists every document of the workspace, live and in the trash, by title.
func allDocs() (map[string]docInfo, bool) {
	out := map[string]docInfo{}
	for _, m := range []string{"documents.list", "documents.deleted"} {
		for off := 0; ; off += 100 {
			a := api(m, map[string]any{"limit": 100, "offset": off}, 30*time.Second)
			if a.err != nil || a.status != 200 {
				fmt.Printf("%s: %s\n", m, a.text())
				return nil, false
			}
			ds, _ := a.json()["data"].([]any)
			for _, x := range ds {
				d, _ := x.(map[string]any)
				di := docInfo{id: str(d, "id"), title: str(d, "title"), text: str(d, "text"), deleted: m == "documents.deleted" || str(d, "deletedAt") != ""}
				if prev, ok := out[di.title]; ok && !prev.deleted && di.deleted {
					continue
				}
				if di.text == "" && !di.deleted {
					// a list may leave the text out: read the document itself
					b := api("documents.info", map[string]any{"id": di.id}, 20*time.Second)
					if b.err != nil || b.status != 200 {
						fmt.Printf("documents.info %s: %s\n", di.title, b.text())
						return nil, false
					}
					di.text = str(data(b), "text")
				}
				out[di.title] = di
			}
			if len(ds) < 100 {
				break
			}
		}
	}
	return out, true
}

func valueOf(d docInfo, ok bool) string {
	if !ok || d.deleted {
		return "-"
	}
	return tagOf(d.text)
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	os.MkdirAll(stateDir, 0o755)
	if !waitServing(time.Now().Add(240 * time.Second)) {
		fmt.Println("no read-back: Outline did not answer auth.info within 240 s of the heal")
		os.WriteFile(filepath.Join(stateDir, "down"), []byte("Outline did not answer within 240 s\n"), 0o644)
		return 0
	}
	docs, ok := allDocs()
	if !ok {
		os.WriteFile(filepath.Join(stateDir, "down"), []byte("the document lists did not answer\n"), 0o644)
		return 0
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	for _, k := range keys {
		ops := by[k]
		if strings.HasPrefix(k, "a") {
			for _, o := range ops {
				it := o.id()
				switch oc[o.id()] {
				case "ack":
					got := attachmentHash(k)
					it += ";s=ok"
					if got == o.val {
						it += ";f=1"
					} else if got != "?" {
						it += ";f=0;e=" + enc("the file holds "+got)
						if odd++; odd <= 10 {
							fmt.Printf("%s: the uploaded file reads back as %s, not %s\n", k, got, o.val)
						}
					}
				case "failed":
					it += ";s=fail;e=refused"
				default:
					it += ";s=info"
				}
				ids, items = append(ids, o.id()), append(items, it)
			}
			continue
		}
		d, found := docs[k]
		v := valueOf(d, found)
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
				if i == lastAck {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the document holds "+v)
					}
				}
			case "failed":
				it += ";s=fail;e=refused"
				if v == o.val && o.val != "-" && !cand[v] {
					it += ";f=1"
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
			if odd++; odd <= 10 {
				fmt.Printf("%s holds %s, which no acknowledged or unknown write left there (expected %s)\n", k, v, strings.Join(cs, " or "))
			}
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

// attachmentHash reads an uploaded file back through attachments.redirect: the first 12 hex
// digits of its sha256, "missing" when Outline has no file for it, "?" when it did not answer.
func attachmentHash(k string) string {
	var id string
	for _, l := range readLines(filepath.Join(stateDir, "attachments")) {
		if f := strings.Fields(l); len(f) == 2 && f[0] == k {
			id = f[1]
		}
	}
	if id == "" {
		// /tmp is gone after a power cut: find the attachment by its name
		id = attachmentByName(k + ".bin")
	}
	if id == "" {
		return "?"
	}
	for t := 0; t < 5; t++ {
		req, _ := http.NewRequest("GET", base+"/api/attachments.redirect?id="+url.QueryEscape(id), nil)
		req.Header.Set("Authorization", "Bearer "+apiKey())
		a := do(req, 30*time.Second)
		if a.err == nil && a.status == 200 {
			h := sha256.Sum256(a.body)
			return hex.EncodeToString(h[:])[:12]
		}
		if a.err == nil && (a.status == 404 || a.status == 400) {
			return "missing"
		}
		fmt.Printf("%s: %s\n", k, a.text())
		time.Sleep(2 * time.Second)
	}
	return "?"
}

// attachmentByName lists the admin's attachments and returns the id of the one named name.
func attachmentByName(name string) string {
	for off := 0; off < 2000; off += 100 {
		a := api("attachments.list", map[string]any{"limit": 100, "offset": off}, 30*time.Second)
		if a.err != nil || a.status != 200 {
			return ""
		}
		ds, _ := a.json()["data"].([]any)
		for _, x := range ds {
			d, _ := x.(map[string]any)
			if str(d, "name") == name {
				return str(d, "id")
			}
		}
		if len(ds) < 100 {
			return ""
		}
	}
	return ""
}

// ---- the checks ----

// checkRevisions: every live document's newest revision holds the document's text.
func checkRevisions() int {
	if !waitServing(time.Now().Add(20 * time.Second)) {
		return 2
	}
	docs, ok := allDocs()
	if !ok {
		return 2
	}
	var bad []string
	n := 0
	for t, d := range docs {
		if d.deleted || !strings.HasPrefix(t, "d") {
			continue
		}
		n++
		a := api("revisions.list", map[string]any{"documentId": d.id, "limit": 1}, 20*time.Second)
		if a.err != nil || a.status != 200 {
			return 2
		}
		rs, _ := a.json()["data"].([]any)
		latest := "none"
		if len(rs) > 0 {
			// a list leaves the content out: read the newest revision itself
			rv, _ := rs[0].(map[string]any)
			b := api("revisions.info", map[string]any{"id": str(rv, "id")}, 20*time.Second)
			if b.err != nil || b.status != 200 {
				return 2
			}
			latest = tagOf(str(data(b), "text"))
		}
		if latest != tagOf(d.text) {
			bad = append(bad, fmt.Sprintf("%s holds %s, its newest revision %s", t, tagOf(d.text), latest))
		}
	}
	sort.Strings(bad)
	if len(bad) > 0 {
		for _, b := range bad[:min(10, len(bad))] {
			fmt.Println(b)
		}
		fmt.Printf("%d of %d documents have no revision of their text\n", len(bad), n)
		return 1
	}
	return 0
}

// checkSearch: a search for each live document's tag finds the document.
func checkSearch() int {
	if !waitServing(time.Now().Add(20 * time.Second)) {
		return 2
	}
	docs, ok := allDocs()
	if !ok {
		return 2
	}
	var bad []string
	n := 0
	for t, d := range docs {
		if d.deleted || !strings.HasPrefix(t, "d") {
			continue
		}
		n++
		tag := tagOf(d.text)
		a := api("documents.search", map[string]any{"query": tag, "limit": 25}, 20*time.Second)
		if a.err != nil || a.status != 200 {
			return 2
		}
		rs, _ := a.json()["data"].([]any)
		found := false
		for _, x := range rs {
			m, _ := x.(map[string]any)
			doc, _ := m["document"].(map[string]any)
			if str(doc, "id") == d.id {
				found = true
			}
		}
		if !found {
			bad = append(bad, fmt.Sprintf("%s: a search for %s does not find it", t, tag))
		}
	}
	sort.Strings(bad)
	if len(bad) > 0 {
		for _, b := range bad[:min(10, len(bad))] {
			fmt.Println(b)
		}
		fmt.Printf("%d of %d documents are not found by their text\n", len(bad), n)
		return 1
	}
	return 0
}

func checkServes() int {
	cs := collections()
	if len(cs) == 0 {
		return 1
	}
	a := api("documents.create", map[string]any{"title": fmt.Sprintf("serves-%d", time.Now().UnixNano()%1000000),
		"text": "serves", "collectionId": cs[0], "publish": true}, 20*time.Second)
	if a.err != nil || a.status != 200 {
		fmt.Println("documents.create:", a.text())
		return 1
	}
	return 0
}

// ---- readiness and setup ----

func cmdReady() int {
	req, _ := http.NewRequest("GET", base+"/_health", nil)
	a := do(req, 4*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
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
	d, err := os.Open(filepath.Dir(path))
	if err == nil {
		syscall.Fsync(int(d.Fd()))
		d.Close()
	}
	return nil
}

func cmdInit() int {
	deadline := time.Now().Add(300 * time.Second)
	for cmdReady() != 0 {
		if time.Now().After(deadline) {
			fmt.Println("Outline did not answer /_health within 300 s")
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	jar, _ := cookiejar.New(nil)
	cc := &http.Client{Jar: jar, Timeout: 60 * time.Second, Transport: &http.Transport{DisableKeepAlives: true},
		CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	post := func(method string, body any, csrf string) answer {
		b, _ := json.Marshal(body)
		req, _ := http.NewRequest("POST", base+"/api/"+method, bytes.NewReader(b))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		if csrf != "" {
			req.Header.Set("x-csrf-token", csrf)
		}
		res, err := cc.Do(req)
		if err != nil {
			return answer{err: err}
		}
		defer res.Body.Close()
		rb, _ := io.ReadAll(res.Body)
		return answer{status: res.StatusCode, body: rb}
	}
	a := post("installation.create", map[string]any{"teamName": "hydo", "userName": "Hydo Admin", "userEmail": "admin@example.com"}, "")
	fmt.Println("installation.create:", a.text())
	if a.err != nil || a.status >= 400 {
		return 1
	}
	// the CSRF token: a GET sets the cookie csrfToken
	if res, err := cc.Get(base + "/home"); err == nil {
		io.Copy(io.Discard, res.Body)
		res.Body.Close()
	}
	u, _ := url.Parse(base)
	csrf := ""
	var names []string
	for _, ck := range jar.Cookies(u) {
		names = append(names, ck.Name)
		if ck.Name == "csrfToken" {
			csrf = ck.Value
		}
	}
	fmt.Println("cookies:", strings.Join(names, " "))
	a = post("apiKeys.create", map[string]any{"name": "hydo"}, csrf)
	key := str(data(a), "value")
	if key == "" {
		fmt.Println("apiKeys.create:", a.text())
		return 1
	}
	if err := writeSynced(filepath.Join(keyDir, "key"), []byte(key+"\n")); err != nil {
		fmt.Println(err)
		return 1
	}
	var cs []string
	for _, name := range []string{"Engineering", "Handbook"} {
		a := api("collections.create", map[string]any{"name": name, "permission": "read_write"}, 30*time.Second)
		id := str(data(a), "id")
		if id == "" {
			fmt.Println("collections.create:", a.text())
			return 1
		}
		cs = append(cs, id)
	}
	if err := writeSynced(filepath.Join(keyDir, "collections"), []byte(strings.Join(cs, "\n")+"\n")); err != nil {
		fmt.Println(err)
		return 1
	}
	fmt.Println("collections:", strings.Join(cs, " "))
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: olc ready|init|op|read|readback|check|api ...")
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
	case "read":
		rc = read()
	case "readback":
		rc = readBack()
	case "check":
		switch os.Args[2] {
		case "revisions":
			rc = checkRevisions()
		case "search":
			rc = checkSearch()
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "api":
		var body any = map[string]any{}
		if len(os.Args) > 3 {
			json.Unmarshal([]byte(os.Args[3]), &body)
		}
		a := api(os.Args[2], body, 30*time.Second)
		fmt.Println(a.text())
	default:
		rc = 2
	}
	os.Exit(rc)
}
