// ndc is the test client of the Navidrome example: the workload's playlists and plays through
// the Subsonic API that Navidrome serves, the read-back and the checks.
//
//	ndc ready               Navidrome answers GET /ping
//	ndc init                eight short WAV files in the music folder, the first administrator
//	                        (POST /auth/createAdmin), a scan, and the shared playlist
//	ndc op save             one playlist of the command: its create with one song, one or two
//	                        adds of a song, and in one command of four a delete
//	ndc op add              one song added to the shared playlist (updatePlaylist)
//	ndc op play             one play of the first song (scrobble with submission=true)
//	ndc readback            the final: of the messages check: each playlist write's effect
//	ndc check shared        the shared playlist holds every acknowledged add
//	ndc check plays         the first song's play count counts every acknowledged play
//	ndc check serves        Navidrome makes a new playlist and lists it
//
// Navidrome listens on 10.89.0.11:4533. A Subsonic answer is HTTP 200 also for an error; its
// status "failed" with an error code other than 0 refused the request, and the code 0 (a
// generic error, such as a failed database write) leaves the outcome unknown.
//
// Keys and values. A playlist is the register p<n> (n is the command that made it), named
// hydo-p<n>-<seed>. Its value is t<k>, its number of songs. The history w (a messages check) has
// one id per write, <letter>.<key>.<seq>.<value>:
//
//	create  p  createPlaylist with one song (value t1)
//	add     e  updatePlaylist with songIdToAdd (value t<k>)
//	delete  x  deletePlaylist (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): see above; a timeout and no
// answer are unknown. A key whose write ended unknown takes no further writes. A create is never
// sent again: Navidrome chooses the playlist's id, so a second try would make a second playlist.
// The adds to the shared playlist and the plays have their own journals (adds, plays).
package main

import (
	"bytes"
	"encoding/binary"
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
	base     = "http://10.89.0.11:4533"
	keyDir   = "/data/ndc"
	musicDir = "/data/vol/music" // the service's /music
	user     = "admin"
	pass     = "hydo-navidrome"
	prog     = "ndc"
	songs    = 8
	// the prefix of the events of a reaction (A=nd.save_acked+<ms>:cut)
	eventPrefix = "nd"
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

// seed is the run's seed. init keeps it in /data/ndc/seed: the read-back, a final command, may run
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

// sub calls a Subsonic endpoint with the user's password and returns the answer, the
// subsonic-response object, and the outcome.
func sub(endpoint string, q url.Values, timeout time.Duration) (answer, map[string]any, string, string) {
	if q == nil {
		q = url.Values{}
	}
	q.Set("u", user)
	q.Set("p", pass)
	q.Set("v", "1.16.1")
	q.Set("c", "hydo")
	q.Set("f", "json")
	a := do("GET", "/rest/"+endpoint+"?"+q.Encode(), nil, nil, timeout)
	var w struct {
		R map[string]any `json:"subsonic-response"`
	}
	if a.err != nil {
		return a, nil, "unknown", a.err.Error()
	}
	if a.status != 200 {
		oc, why := outcome(a)
		return a, nil, oc, why
	}
	if json.Unmarshal(a.body, &w) != nil || w.R == nil {
		return a, nil, "unknown", "not a Subsonic answer: " + a.text()
	}
	if str(w.R, "status") == "ok" {
		return a, w.R, "ack", ""
	}
	e, _ := w.R["error"].(map[string]any)
	code, _ := e["code"].(float64)
	if code == 0 {
		return a, w.R, "unknown", a.text()
	}
	return a, w.R, "failed", a.text()
}

func songIDs() []string { return readLines(filepath.Join(keyDir, "songs")) }

func sharedID() string {
	l := readLines(filepath.Join(keyDir, "shared"))
	if len(l) == 0 {
		return ""
	}
	return l[0]
}

func name(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

// ---- init ----

func ready() int {
	a := do("GET", "/ping", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

// wav is one second of a tone, 8 kHz, 8 bits, mono: a file that Navidrome's scanner takes.
func wav(i int) []byte {
	const rate = 8000
	data := make([]byte, rate)
	for t := range data {
		if (t/(10+i))%2 == 0 {
			data[t] = 160
		} else {
			data[t] = 96
		}
	}
	var b bytes.Buffer
	b.WriteString("RIFF")
	binary.Write(&b, binary.LittleEndian, uint32(36+len(data)))
	b.WriteString("WAVEfmt ")
	binary.Write(&b, binary.LittleEndian, uint32(16))
	binary.Write(&b, binary.LittleEndian, uint16(1))
	binary.Write(&b, binary.LittleEndian, uint16(1))
	binary.Write(&b, binary.LittleEndian, uint32(rate))
	binary.Write(&b, binary.LittleEndian, uint32(rate))
	binary.Write(&b, binary.LittleEndian, uint16(1))
	binary.Write(&b, binary.LittleEndian, uint16(8))
	b.WriteString("data")
	binary.Write(&b, binary.LittleEndian, uint32(len(data)))
	b.Write(data)
	return b.Bytes()
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if sharedID() != "" {
		fmt.Println("ndc: init: done before")
		return 0
	}
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	os.MkdirAll(filepath.Join(musicDir, "hydo"), 0o755)
	for i := 0; i < songs; i++ {
		os.WriteFile(filepath.Join(musicDir, "hydo", fmt.Sprintf("hydo-song-%d.wav", i)), wav(i), 0o644)
	}
	syscall.Sync()
	a := do("POST", "/auth/createAdmin", map[string]string{"Content-Type": "application/json"},
		jsonBody(map[string]any{"username": user, "password": pass}), 60*time.Second)
	if a.err != nil || (a.status != 200 && a.status != 403) {
		fmt.Println("ndc: init: createAdmin:", a.err, a.text())
		return 1
	}
	if _, _, oc, why := sub("startScan", url.Values{"fullScan": {"true"}}, 60*time.Second); oc != "ack" {
		fmt.Println("ndc: init: startScan:", why)
		return 1
	}
	var ids []string
	for i := 0; ; i++ {
		time.Sleep(2 * time.Second)
		_, r, oc, _ := sub("search3", url.Values{"query": {""}, "songCount": {"100"}, "artistCount": {"0"}, "albumCount": {"0"}}, 30*time.Second)
		ids = ids[:0]
		if oc == "ack" {
			sr, _ := r["searchResult3"].(map[string]any)
			ss, _ := sr["song"].([]any)
			for _, s := range ss {
				m, _ := s.(map[string]any)
				ids = append(ids, str(m, "id"))
			}
		}
		_, st, _, _ := sub("getScanStatus", nil, 30*time.Second)
		ss, _ := st["scanStatus"].(map[string]any)
		scanning, _ := ss["scanning"].(bool)
		if len(ids) >= songs && !scanning {
			break
		}
		if i > 90 {
			fmt.Printf("ndc: init: the scan found %d of %d songs\n", len(ids), songs)
			return 1
		}
	}
	sort.Strings(ids)
	for _, id := range ids {
		appendSynced(filepath.Join(keyDir, "songs"), id)
	}
	_, r, oc, why := sub("createPlaylist", url.Values{"name": {name("shared")}}, 30*time.Second)
	pl, _ := r["playlist"].(map[string]any)
	if oc != "ack" || str(pl, "id") == "" {
		fmt.Println("ndc: init: the shared playlist:", why)
		return 1
	}
	appendSynced(filepath.Join(keyDir, "shared"), str(pl, "id"))
	fmt.Printf("ndc: init: %d songs, the shared playlist %s\n", len(ids), str(pl, "id"))
	return 0
}

// ---- the workload ----

func pick(r *rand.Rand) string {
	s := songIDs()
	if len(s) == 0 {
		return ""
	}
	return s[r.IntN(len(s))]
}

// opSave: the command's playlist. The create with one song, then one or two adds, and in one
// command of four a delete. A write whose outcome is not certain ends the command.
func opSave() int {
	r := rng()
	key := "p" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "t1"}
	begin(o)
	_, res, oc, why := sub("createPlaylist", url.Values{"name": {name(key)}, "songId": {pick(r)}}, 30*time.Second)
	pl, _ := res["playlist"].(map[string]any)
	pid := str(pl, "id")
	if oc == "ack" && pid == "" {
		oc, why = "unknown", "no playlist in the answer"
	}
	finish(o, oc, pid, why)
	if oc != "ack" {
		return 0
	}
	adds := 1 + r.IntN(2)
	for i := 0; i < adds; i++ {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"e", key, seq, "t" + strconv.Itoa(seq)}
		begin(o)
		_, _, oc, why := sub("updatePlaylist", url.Values{"playlistId": {pid}, "songIdToAdd": {pick(r)}}, 30*time.Second)
		finish(o, oc, pid, why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		_, _, oc, why := sub("deletePlaylist", url.Values{"id": {pid}}, 30*time.Second)
		finish(o, oc, pid, why)
	}
	return 0
}

// counted runs one write of a counter (an add to the shared playlist, a play) and keeps its
// outcome in the journal file, synced before the history record.
func counted(journal, what string, q url.Values, endpoint string) int {
	id := fmt.Sprintf("%s.%d", what, cmdID())
	hrec("c", cmdID(), "invoke", what, "c", id)
	_, _, oc, why := sub(endpoint, q, 30*time.Second)
	appendSynced(filepath.Join(keyDir, journal), id+" "+oc)
	hrec("c", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], what, "c", id)
	if oc == "ack" {
		event(eventPrefix + "." + what + "_acked")
	} else {
		fmt.Fprintf(os.Stderr, "ndc: %s: %s: %s\n", id, oc, why)
	}
	return 0
}

func opAdd() int {
	return counted("adds", "add", url.Values{"playlistId": {sharedID()}, "songIdToAdd": {pick(rng())}}, "updatePlaylist")
}

func opPlay() int {
	s := songIDs()
	if len(s) == 0 {
		return 0
	}
	// each play has its own time, so no two plays look like one
	t := time.Now().UnixMilli()*1000 + int64(cmdID()%1000)
	return counted("plays", "play", url.Values{"id": {s[0]}, "submission": {"true"}, "time": {strconv.FormatInt(t/1000, 10)}}, "scrobble")
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		if _, _, oc, _ := sub("ping", nil, 10*time.Second); oc == "ack" {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// playlists lists the user's playlists: name -> each playlist's id and song count.
func playlists() (map[string][][2]string, error) {
	_, r, oc, why := sub("getPlaylists", nil, 60*time.Second)
	if oc != "ack" {
		return nil, fmt.Errorf("getPlaylists: %s", why)
	}
	pls, _ := r["playlists"].(map[string]any)
	list, _ := pls["playlist"].([]any)
	out := map[string][][2]string{}
	for _, x := range list {
		m, _ := x.(map[string]any)
		n, _ := m["songCount"].(float64)
		out[str(m, "name")] = append(out[str(m, "name")], [2]string{str(m, "id"), strconv.Itoa(int(n))})
	}
	return out, nil
}

// entries counts a playlist's songs from getPlaylist (the list itself, not the stored count).
func entries(id string) (int, error) {
	_, r, oc, why := sub("getPlaylist", url.Values{"id": {id}}, 60*time.Second)
	if oc != "ack" {
		return 0, fmt.Errorf("getPlaylist %s: %s", id, why)
	}
	pl, _ := r["playlist"].(map[string]any)
	e, _ := pl["entry"].([]any)
	return len(e), nil
}

func readBack() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Navidrome did not answer within 300 s of the heal")
		return 0
	}
	pls, err := playlists()
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	vals := map[string]string{}
	cnt := map[string]int{}
	suffix := fmt.Sprintf("-%d", seed())
	for nm, ps := range pls {
		if !strings.HasPrefix(nm, "hydo-p") || !strings.HasSuffix(nm, suffix) {
			continue
		}
		k := strings.TrimSuffix(strings.TrimPrefix(nm, "hydo-"), suffix)
		cnt[k] = len(ps)
		if len(ps) > 1 {
			vals[k] = fmt.Sprintf("dup%d", len(ps))
			continue
		}
		n, err := entries(ps[0][0])
		if err != nil {
			fmt.Println("no read-back:", err)
			return 0
		}
		vals[k] = "t" + strconv.Itoa(n)
		if ps[0][1] != strconv.Itoa(n) {
			fmt.Printf("%s: songCount %s, but getPlaylist lists %d songs\n", k, ps[0][1], n)
		}
	}
	judge(func(k string) (string, int) {
		if v, ok := vals[k]; ok {
			return v, cnt[k]
		}
		return "x", 0
	})
	return 0
}

// tally reads a counter's journal: the acknowledged and the unknown writes.
func tally(journal string) (acked, unknown int) {
	oc := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, journal)) {
		f := strings.Fields(l)
		if len(f) != 2 {
			continue
		}
		if f[1] == "unknown" && oc[f[0]] != "" && oc[f[0]] != "unknown" {
			continue
		}
		oc[f[0]] = f[1]
	}
	for _, v := range oc {
		switch v {
		case "ack":
			acked++
		case "unknown":
			unknown++
		}
	}
	return
}

// ---- the checks ----

// checkCounter: the counter holds at least every acknowledged write and at most every write that
// may have taken effect.
func checkCounter(what string, got int, acked, unknown int) int {
	if got < acked || got > acked+unknown {
		fmt.Printf("ndc: check %s: %d counted, but %d were acknowledged and %d had no certain outcome\n", what, got, acked, unknown)
		return 1
	}
	fmt.Printf("ndc: check %s: %d counted, %d acknowledged, %d unknown\n", what, got, acked, unknown)
	return 0
}

func checkShared() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("ndc: check shared: Navidrome did not answer within 300 s of the heal")
		return 1
	}
	if sharedID() == "" {
		return 0
	}
	n, err := entries(sharedID())
	if err != nil {
		fmt.Println("ndc: check shared:", err)
		return 1
	}
	acked, unknown := tally("adds")
	return checkCounter("shared", n, acked, unknown)
}

func checkPlays() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("ndc: check plays: Navidrome did not answer within 300 s of the heal")
		return 1
	}
	s := songIDs()
	if len(s) == 0 {
		return 0
	}
	_, r, oc, why := sub("getSong", url.Values{"id": {s[0]}}, 60*time.Second)
	if oc != "ack" {
		fmt.Println("ndc: check plays: getSong:", why)
		return 1
	}
	song, _ := r["song"].(map[string]any)
	n, _ := song["playCount"].(float64)
	acked, unknown := tally("plays")
	return checkCounter("plays", int(n), acked, unknown)
}

func checkServes() int {
	nm := fmt.Sprintf("hydo-serves-%d", time.Now().UnixNano()%1000000)
	_, r, oc, why := sub("createPlaylist", url.Values{"name": {nm}}, 20*time.Second)
	pl, _ := r["playlist"].(map[string]any)
	if oc != "ack" || str(pl, "id") == "" {
		fmt.Println("ndc: check serves: createPlaylist:", why)
		return 1
	}
	pls, err := playlists()
	if err != nil || len(pls[nm]) == 0 {
		fmt.Println("ndc: check serves: the new playlist is not listed:", err)
		return 1
	}
	sub("deletePlaylist", url.Values{"id": {str(pl, "id")}}, 20*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: ndc ready|init|op save|op add|op play|readback|check shared|check plays|check serves")
		os.Exit(2)
	}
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
	case "op add":
		rc = opAdd()
	case "op play":
		rc = opPlay()
	case "readback ":
		rc = readBack()
	case "check shared":
		rc = checkShared()
	case "check plays":
		rc = checkPlays()
	case "check serves":
		rc = checkServes()
	default:
		rc = 2
	}
	os.Exit(rc)
}
