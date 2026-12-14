// imc is the test client of the Immich example: the setup, the workload's uploads and changes
// of the library through Immich's API, the read-back and the final checks.
//
//	imc ready             Immich answers /api/server/ping
//	imc init              the first admin (admin-sign-up), an API key and one album
//	imc op <kind>         one write of the history w; the composer's HYDO_* variables drive it
//	imc readback          the final: of the messages check: each write's effect, read back
//	imc check serves      Immich takes a new upload
//	imc api <METHOD> <path> [<json>]   one request (for a look by hand)
//
// Immich listens on 10.89.0.13:2283. The API key and the album's id are kept in /data/imc,
// synced, so that the read-back after a power cut has them.
//
// A photo is a register: its key is c<n>, where n is the command that first uploaded it, and its
// bytes are a PNG that the command's seed and n decide, kept in /data/imc/files for a re-upload. Its value is the first 12 hex digits of the
// bytes' sha1 while it is in the library, "t" while it is in the trash, and "-" when it is
// deleted for good. Its membership in the album is the register m<n>, "in" or "out". The history
// w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	upload    u  POST /api/assets of new bytes, with the x-immich-checksum header; an answer
//	             that is not certain is sent again with the same bytes, at most 3 times
//	reupload  u  the same bytes of a photo deleted for good, uploaded again: the photo must be
//	             in the library again
//	trash     d  DELETE /api/assets of a photo in the library (into the trash)
//	restore   r  POST /api/trash/restore/assets of a photo in the trash
//	purge     x  DELETE /api/assets with force: true, of a photo in the library or the trash
//	add       p  PUT /api/albums/<album>/assets of a photo in the library
//	remove    q  DELETE /api/albums/<album>/assets of a photo in the album
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges (an
// upload's 200 "duplicate" too); a 4xx fails; every other answer, a timeout and no answer are
// unknown. A key whose write ended unknown takes no further writes.
package main

import (
	"bytes"
	"crypto/sha1"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"image"
	"image/color"
	"image/png"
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
	base     = "http://10.89.0.13:2283"
	stateDir = "/tmp/imc"
	keyDir   = "/data/imc"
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
// (A=im.upload_acked+<ms>:cut, hydo explore --reactive-at im.write_acked@20).
func event(id string) {
	f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintf(f, "HYDO-ASSERT {\"t\":\"sometimes\",\"id\":%q,\"ok\":true}\n", id)
}

func consoleLine(s string) {
	if f, err := os.OpenFile("/dev/console", os.O_WRONLY, 0); err == nil {
		fmt.Fprintln(f, s)
		f.Close()
	}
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

// ---- the photos' bytes ----

// photoFile is the PNG of content n as the first upload sent it: each command has a seed of its
// own, so a re-upload reads the bytes back from the data disk (synced, for a power cut).
func photoFile(n int) []byte {
	p := filepath.Join(keyDir, "files", fmt.Sprintf("c%d.png", n))
	if b, err := os.ReadFile(p); err == nil && len(b) > 0 {
		return b
	}
	b := photo(n)
	writeSynced(p, b)
	return b
}

// photo is a new PNG for content n: its size and pixels come from the command's seed and n.
func photo(n int) []byte {
	r := rand.New(rand.NewPCG(seed(), uint64(n)*7919+1))
	w, h := 8+r.IntN(56), 8+r.IntN(56)
	img := image.NewRGBA(image.Rect(0, 0, w, h))
	for y := 0; y < h; y++ {
		for x := 0; x < w; x++ {
			img.Set(x, y, color.RGBA{uint8(r.IntN(256)), uint8(r.IntN(256)), uint8(r.IntN(256)), 255})
		}
	}
	var b bytes.Buffer
	png.Encode(&b, img)
	return b.Bytes()
}

func sha1hex(b []byte) string {
	s := sha1.Sum(b)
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

func apiKey() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "key"))
	return strings.TrimSpace(string(b))
}

func album() string {
	b, _ := os.ReadFile(filepath.Join(keyDir, "album"))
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
	req.Header.Set("Accept", "application/json")
	req.Header.Set("x-api-key", apiKey())
	return do(req, timeout)
}

func uploadBytes(name string, b []byte, timeout time.Duration) answer {
	var body bytes.Buffer
	mw := multipart.NewWriter(&body)
	t := "2026-11-01T10:00:00.000Z"
	mw.WriteField("fileCreatedAt", t)
	mw.WriteField("fileModifiedAt", t)
	mw.WriteField("filename", name)
	fw, _ := mw.CreateFormFile("assetData", name)
	fw.Write(b)
	mw.Close()
	req, err := http.NewRequest("POST", base+"/api/assets", &body)
	if err != nil {
		return answer{err: err}
	}
	req.Header.Set("Content-Type", mw.FormDataContentType())
	req.Header.Set("Accept", "application/json")
	req.Header.Set("x-api-key", apiKey())
	req.Header.Set("x-immich-checksum", sha1hex(b))
	return do(req, timeout)
}

// ---- the keys' state ----

// keyState is the client's view of a photo: the last write's seq and value, the asset's id, the
// album membership's seq and value, and the 12 hex digits of its bytes.
type keyState struct {
	seq  int
	val  string
	id   string
	mseq int
	mval string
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
		[]byte(fmt.Sprintf("%d %s %s %d %s %s", s.seq, s.val, s.id, s.mseq, s.mval, s.h)), 0o644)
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

func live(s keyState) bool { return s.val != "t" && s.val != "-" }

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("udrxpq", p[0]) {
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
func finish(o op, oc, why, ckey string, after, before keyState) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	switch oc {
	case "ack":
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
		saveState(ckey, after)
	case "failed":
		if before.h != "" {
			saveState(ckey, before)
		}
	default:
		retire(ckey)
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", o.id())
	if oc == "ack" {
		event("im.write_acked")
		if o.kind == "u" {
			event("im.upload_acked")
		}
		if o.kind == "x" {
			event("im.purge_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "imc: %s: %s: %s\n", o.id(), oc, why)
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

// albumOutcome: the album's answer is 200 with one result per id; success: false is a refusal.
func albumOutcome(a answer) (string, string) {
	oc, why := outcome(a)
	if oc != "ack" {
		return oc, why
	}
	var rs []map[string]any
	if json.Unmarshal(a.body, &rs) != nil || len(rs) != 1 {
		return "unknown", a.text()
	}
	if ok, _ := rs[0]["success"].(bool); !ok {
		return "failed", a.text()
	}
	return "ack", ""
}

// send uploads content n, sending it again (at most 3 times in all) while the answer is not
// certain. It returns the last answer and the asset's id.
func send(n int) (string, string, string) {
	b := photoFile(n)
	name := fmt.Sprintf("c%d.png", n)
	var oc, why, id string
	for try := 1; try <= 3; try++ {
		a := uploadBytes(name, b, 40*time.Second)
		oc, why = outcome(a)
		// every answer goes to the command's log: a 200 "duplicate" names the asset it found
		fmt.Fprintf(os.Stderr, "imc: c%d: try %d: %s\n", n, try, a.text())
		if oc != "unknown" {
			id = str(a.obj(), "id")
			break
		}
		time.Sleep(2 * time.Second)
	}
	return oc, why, id
}

func runOp(kind string) int {
	r := rng()
	c := cmdID()
	switch kind {
	case "upload":
		b := photoFile(c)
		h := sha1hex(b)
		k := fmt.Sprintf("c%d", c)
		lock(k)
		defer unlock(k)
		appendSynced(filepath.Join(keyDir, "sums"), k+" "+h)
		o := op{"u", k, 1, h[:12]}
		begin(o)
		oc, why, id := send(c)
		finish(o, oc, why, k, keyState{1, h[:12], id, 0, "out", h[:12]}, keyState{})
	case "reupload":
		if envDef("IMC_REUPLOAD", "yes") == "no" {
			return 0
		}
		k, st := pickKey(r, func(s keyState) bool { return s.val == "-" })
		if k == "" {
			return 0
		}
		defer unlock(k)
		n := atoiDef(strings.TrimPrefix(k, "c"), 0)
		o := op{"u", k, st.seq + 1, st.h}
		begin(o)
		oc, why, id := send(n)
		finish(o, oc, why, k, keyState{o.seq, st.h, id, st.mseq, "out", st.h}, st)
	case "trash", "purge", "restore":
		want := map[string]func(keyState) bool{
			"trash":   live,
			"purge":   func(s keyState) bool { return s.val != "-" },
			"restore": func(s keyState) bool { return s.val == "t" },
		}[kind]
		k, st := pickKey(r, want)
		if k == "" {
			return 0
		}
		defer unlock(k)
		after := st
		after.seq++
		var a answer
		var o op
		switch kind {
		case "trash":
			o = op{"d", k, after.seq, "t"}
			begin(o)
			a = api("DELETE", "assets", map[string]any{"ids": []string{st.id}}, 30*time.Second)
		case "purge":
			o = op{"x", k, after.seq, "-"}
			begin(o)
			a = api("DELETE", "assets", map[string]any{"ids": []string{st.id}, "force": true}, 30*time.Second)
		case "restore":
			o = op{"r", k, after.seq, st.h}
			begin(o)
			a = api("POST", "trash/restore/assets", map[string]any{"ids": []string{st.id}}, 30*time.Second)
		}
		after.val = o.val
		oc, why := outcome(a)
		finish(o, oc, why, k, after, st)
	case "add", "remove":
		in := kind == "remove"
		k, st := pickKey(r, func(s keyState) bool { return live(s) && (s.mval == "in") == in })
		if k == "" {
			return 0
		}
		defer unlock(k)
		after := st
		after.mseq++
		mk := "m" + strings.TrimPrefix(k, "c")
		var a answer
		var o op
		if kind == "add" {
			o = op{"p", mk, after.mseq, "in"}
			begin(o)
			a = api("PUT", "albums/"+album()+"/assets", map[string]any{"ids": []string{st.id}}, 30*time.Second)
		} else {
			o = op{"q", mk, after.mseq, "out"}
			begin(o)
			a = api("DELETE", "albums/"+album()+"/assets", map[string]any{"ids": []string{st.id}}, 30*time.Second)
		}
		after.mval = o.val
		oc, why := albumOutcome(a)
		finish(o, oc, why, k, after, st)
	default:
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
		a := api("GET", "users/me", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type found struct {
	id      string
	trashed bool
}

// byChecksum lists the assets with the given sha1, in the library and in the trash.
func byChecksum(h string) ([]found, bool) {
	raw, _ := hex.DecodeString(h)
	a := api("POST", "search/metadata", map[string]any{"checksum": base64.StdEncoding.EncodeToString(raw),
		"withDeleted": true, "size": 50}, 30*time.Second)
	if a.err != nil || a.status != 200 {
		fmt.Println("search/metadata:", a.text())
		return nil, false
	}
	assets, _ := a.obj()["assets"].(map[string]any)
	items, _ := assets["items"].([]any)
	var out []found
	for _, it := range items {
		m, _ := it.(map[string]any)
		t, _ := m["isTrashed"].(bool)
		out = append(out, found{str(m, "id"), t})
	}
	return out, true
}

// original reads an asset's original file: the 12 hex digits of its sha1, "nofile" when Immich
// does not give it, "?" when Immich did not answer.
func original(id string) string {
	req, _ := http.NewRequest("GET", base+"/api/assets/"+id+"/original", nil)
	req.Header.Set("x-api-key", apiKey())
	a := do(req, 60*time.Second)
	switch {
	case a.err != nil:
		return "?"
	case a.status == 200:
		return sha1hex(a.body)[:12]
	case a.status == 502 || a.status == 503 || a.status == 504:
		return "?"
	}
	return "nofile"
}

// trashView lists the ids that Immich's trash shows: the timeline with isTrashed=true, which
// leaves out the assets deleted for good (status deleted) that wait for their deletion job.
func trashView() (map[string]bool, bool) {
	out := map[string]bool{}
	a := api("GET", "timeline/buckets?isTrashed=true", nil, 30*time.Second)
	var bs []map[string]any
	if a.err != nil || a.status != 200 || json.Unmarshal(a.body, &bs) != nil {
		fmt.Println("timeline/buckets:", a.text())
		return nil, false
	}
	for _, b := range bs {
		tb := str(b, "timeBucket")
		a := api("GET", "timeline/bucket?isTrashed=true&timeBucket="+url.QueryEscape(tb), nil, 30*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("timeline/bucket:", a.text())
			return nil, false
		}
		ids, _ := a.obj()["id"].([]any)
		for _, x := range ids {
			if id, ok := x.(string); ok {
				out[id] = true
			}
		}
	}
	return out, true
}

// albumMembers lists the ids of the album's assets.
func albumMembers() (map[string]bool, bool) {
	out := map[string]bool{}
	for page := 1; page < 50; page++ {
		a := api("POST", "search/metadata", map[string]any{"albumIds": []string{album()}, "size": 1000, "page": page}, 30*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("album search:", a.text())
			return nil, false
		}
		assets, _ := a.obj()["assets"].(map[string]any)
		items, _ := assets["items"].([]any)
		for _, it := range items {
			m, _ := it.(map[string]any)
			out[str(m, "id")] = true
		}
		if np, _ := assets["nextPage"].(string); np == "" {
			break
		}
	}
	return out, true
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Immich did not answer users/me within 300 s of the heal")
		return 0
	}
	for _, l := range readLines(filepath.Join(keyDir, "probe")) {
		consoleLine(l)
	}
	sums := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "sums")) {
		if f := strings.Fields(l); len(f) == 2 {
			sums[f[0]] = f[1]
		}
	}
	members, mok := albumMembers()
	trash, tok := trashView()
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	cur := map[string]string{}   // c key -> its value now
	curID := map[string]string{} // c key -> the asset's id
	var ids, items []string
	odd := 0
	say := func(f string, a ...any) {
		if odd++; odd <= 12 {
			fmt.Printf(f+"\n", a...)
		}
	}
	judge := func(k string, ops []op, v string) {
		lastAck := -1
		for i, o := range ops {
			if oc[o.id()] == "ack" {
				lastAck = i
			}
		}
		cand := map[string]bool{}
		if lastAck >= 0 {
			cand[ops[lastAck].val] = true
		} else if strings.HasPrefix(k, "m") {
			cand["out"] = true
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
				if i == lastAck && v != "" {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the photo is "+v)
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
		if !strings.HasPrefix(k, "c") {
			continue
		}
		h := sums[k]
		v := ""
		if h == "" {
			say("%s: no checksum recorded", k)
		} else if fs, ok := byChecksum(h); ok {
			switch len(fs) {
			case 0:
				v = "-"
				// the client's last known asset of the key, as Immich shows it now (the
				// console keeps it: the read-back's own output is not kept)
				if st, ok := loadState(k); ok && st.id != "" {
					a := api("GET", "assets/"+st.id, nil, 20*time.Second)
					m := a.obj()
					consoleLine(fmt.Sprintf("imc: readback: %s: no asset holds its bytes; asset %s: HTTP %d checksum=%v isTrashed=%v visibility=%v isOffline=%v want=%s",
						k, st.id, a.status, m["checksum"], m["isTrashed"], m["visibility"], m["isOffline"], h))
				}
			case 1:
				got := original(fs[0].id)
				curID[k] = fs[0].id
				switch {
				case got == "?":
					v = ""
				case fs[0].trashed && tok && !trash[fs[0].id]:
					// deleted for good, its deletion job not run: the user sees it nowhere
					v = "-"
					// and the same bytes uploaded now: the answer names that asset (RESULTS.md,
					// finding 1)
					n := atoiDef(strings.TrimPrefix(k, "c"), 0)
					again := uploadBytes(fmt.Sprintf("c%d.png", n), photoFile(n), 30*time.Second)
					consoleLine(fmt.Sprintf("imc: readback: %s: asset %s is deleted for good but its row and file remain (original %s); the same bytes uploaded again: %s",
						k, fs[0].id, got, again.text()))
				case fs[0].trashed && got == h[:12]:
					v = "t"
				case fs[0].trashed:
					v = "t!" + got
				case got == h[:12]:
					v = h[:12]
				default:
					v = got
				}
			default:
				v = fmt.Sprintf("dup%d", len(fs))
				say("%s: %d assets hold the same bytes", k, len(fs))
			}
		}
		cur[k] = v
		judge(k, by[k], v)
	}
	for _, k := range keys {
		if !strings.HasPrefix(k, "m") {
			continue
		}
		ck := "c" + strings.TrimPrefix(k, "m")
		v := ""
		plain := true // the photo was never deleted for good nor uploaded again
		for _, o := range by[ck] {
			if o.kind == "x" || (o.kind == "u" && o.seq > 1) {
				plain = false
			}
		}
		if mok && plain && cur[ck] != "" && cur[ck] == sums[ck][:min(12, len(sums[ck]))] {
			v = "out"
			if members[curID[ck]] {
				v = "in"
			}
		}
		judge(k, by[k], v)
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

// checkServes: Immich takes a new upload (content 1000000 + the time's second, never a
// workload's).
func checkServes() int {
	n := 1000000 + int(time.Now().Unix()%100000)
	a := uploadBytes(fmt.Sprintf("serves%d.png", n), photo(n), 30*time.Second)
	if a.err == nil && (a.status == 201 || a.status == 200) {
		return 0
	}
	fmt.Println("upload:", a.text())
	return 1
}

// cmdProbe measures the re-upload after a delete for good on a quiet Immich, once for each delay
// in seconds: upload a new photo, delete it with force: true, wait, upload the same bytes again,
// and 60 s later look whether the photo is in the library. It writes one line per delay to
// /data/imc/probe, which the read-back prints.
func cmdProbe(delays []string) int {
	type res struct {
		d, first, again, id string
	}
	var rs []res
	for i, ds := range delays {
		n := 2000000 + i
		b := photo(n)
		a := uploadBytes(fmt.Sprintf("probe%d.png", n), b, 30*time.Second)
		id := str(a.obj(), "id")
		first := a.text()
		x := api("DELETE", "assets", map[string]any{"ids": []string{id}, "force": true}, 30*time.Second)
		time.Sleep(time.Duration(atoiDef(ds, 1)) * time.Second)
		a = uploadBytes(fmt.Sprintf("probe%d.png", n), b, 30*time.Second)
		rs = append(rs, res{ds, first + " / delete " + x.text(), a.text(), str(a.obj(), "id")})
		appendSynced(filepath.Join(keyDir, "probe-ids"), fmt.Sprintf("%s %s %d", ds, str(a.obj(), "id"), a.status))
	}
	time.Sleep(60 * time.Second)
	for _, r := range rs {
		g := api("GET", "assets/"+r.id, nil, 20*time.Second)
		o := "?"
		if r.id != "" {
			o = original(r.id)
		}
		// the setup's console is not kept: the read-back prints the file
		appendSynced(filepath.Join(keyDir, "probe"), fmt.Sprintf("imc: probe: delay %ss: upload %s; upload again: %s; 60 s later the asset: HTTP %d, its original: %s",
			r.d, r.first, r.again, g.status, o))
	}
	return 0
}

// checkProbe: every re-upload of the probe that Immich acknowledged is an asset of the library
// (no probe: it holds at once).
func checkProbe() int {
	bad := 0
	for _, l := range readLines(filepath.Join(keyDir, "probe-ids")) {
		f := strings.Fields(l)
		if len(f) != 3 || (f[2] != "200" && f[2] != "201") {
			continue
		}
		a := api("GET", "assets/"+f[1], nil, 20*time.Second)
		if a.err == nil && a.status == 400 {
			fmt.Printf("the re-upload %s s after a delete for good was answered %s, and asset %s is gone: %s\n", f[0], f[2], f[1], a.text())
			bad++
		}
	}
	if bad > 0 {
		return 1
	}
	return 0
}

func cmdReady() int {
	req, _ := http.NewRequest("GET", base+"/api/server/ping", nil)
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
			fmt.Println("Immich did not answer /api/server/ping within 600 s")
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	post := func(path string, body any, token string) answer {
		b, _ := json.Marshal(body)
		req, _ := http.NewRequest("POST", base+"/api/"+path, bytes.NewReader(b))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		if token != "" {
			req.Header.Set("Authorization", "Bearer "+token)
		}
		return do(req, 60*time.Second)
	}
	a := post("auth/admin-sign-up", map[string]any{"email": "admin@example.com", "password": "hydo-admin-1", "name": "Hydo Admin"}, "")
	fmt.Println("admin-sign-up:", a.text())
	if a.err != nil || a.status >= 400 {
		return 1
	}
	a = post("auth/login", map[string]any{"email": "admin@example.com", "password": "hydo-admin-1"}, "")
	tok := str(a.obj(), "accessToken")
	if tok == "" {
		fmt.Println("login:", a.text())
		return 1
	}
	a = post("api-keys", map[string]any{"name": "hydo", "permissions": []string{"all"}}, tok)
	key := str(a.obj(), "secret")
	if key == "" {
		fmt.Println("api-keys:", a.text())
		return 1
	}
	if err := writeSynced(filepath.Join(keyDir, "key"), []byte(key+"\n")); err != nil {
		fmt.Println(err)
		return 1
	}
	a = api("POST", "albums", map[string]any{"albumName": "Hydo"}, 30*time.Second)
	id := str(a.obj(), "id")
	if id == "" {
		fmt.Println("albums:", a.text())
		return 1
	}
	if err := writeSynced(filepath.Join(keyDir, "album"), []byte(id+"\n")); err != nil {
		fmt.Println(err)
		return 1
	}
	fmt.Println("album:", id)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: imc ready|init|op|readback|check|api ...")
		os.Exit(2)
	}
	var rc int
	switch os.Args[1] {
	case "ready":
		rc = cmdReady()
	case "init":
		rc = cmdInit()
		if p := os.Getenv("IMC_PROBE"); rc == 0 && p != "" {
			rc = cmdProbe(strings.FieldsFunc(p, func(r rune) bool { return r == ',' || r == ' ' }))
		}
	case "op":
		rc = runOp(os.Args[2])
	case "readback":
		rc = readBack()
	case "check":
		switch os.Args[2] {
		case "serves":
			rc = checkServes()
		case "probe":
			rc = checkProbe()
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
