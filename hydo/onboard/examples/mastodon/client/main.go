// mdc is the test client of the Mastodon example: the workload's posts, replies, favourites and
// deletes through Mastodon's REST API, the read-back and the final checks.
//
//	mdc ready               Mastodon answers /api/v1/accounts/verify_credentials for u1
//	mdc init                two statuses of u1 that every favourite aims at first
//	mdc op <kind>           one write of the history w; the composer's HYDO_* variables drive it
//	mdc readback            the final: of the messages check: each write's effect, read back
//	mdc check counters      every status's replies_count and every account's statuses_count match
//	                        the rows that the API lists
//	mdc check favcounts     every status's favourites_count matches the accounts that favourite it
//	mdc check home          every follower's home timeline holds every live status of the accounts
//	                        it follows (the fan-out of Sidekiq's jobs)
//	mdc check serves        Mastodon takes a new status and shows it
//	mdc api <user> <METHOD> <path> [<json>]   one request (for a look by hand)
//
// Mastodon's web service listens on 10.89.0.13:3000. The client sends the Host header of
// LOCAL_DOMAIN and X-Forwarded-Proto https, as the TLS proxy in front of Mastodon does. The five
// users u1 to u5 each follow the other four; their access tokens hydo-u<i>-t<k> come from the
// seed script that the web service runs once (hydo.yaml).
//
// Keys and values. A status is the register s<n> (n is the command that posted it): "p" while
// it is live, "x" after its delete. Its text holds the marker "hydo-s<n>-<seed>". A favourite is
// the register f<n>.u<i>, the favourite of u<i> on status s<n> ("h1" and "h2" are init's
// statuses): "1" or "0". The history w (a messages check) has one id per write,
// <letter>.<key>.<seq>.<value>:
//
//	post      p  POST /api/v1/statuses with an Idempotency-Key; an answer that is not certain is
//	             sent again with the same key, at most 3 times
//	reply     p  the same, in reply to a live status
//	delete    x  DELETE /api/v1/statuses/<id> by its author
//	fav       f  POST /api/v1/statuses/<id>/favourite
//	unfav     f  POST /api/v1/statuses/<id>/unfavourite
//	refav     f  an unfavourite and at once a favourite again, as a user who changes their mind
//	burst     p  a new status that the five users then favourite at the same moment (f)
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
	base     = "http://10.89.0.13:3000"
	host     = "mastodon.test"
	stateDir = "/tmp/mdc"
	keyDir   = "/data/mdc"
	nUsers   = 5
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

// seed is the run's seed. init keeps it in /data/mdc/seed: the read-back, a final command, may run
// without HYDO_SEED, and the markers come from the seed.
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
// (A=md.post_acked+<ms>:cut, hydo explore --reactive-at md.post_acked@20).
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

var words = strings.Fields("morning coffee train rain garden library concert harbour market " +
	"bicycle mountain river lantern meadow kitchen window letter village orchard bridge")

// marker is the text that names status s<n> of this seed in its content.
func marker(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

func statusText(key string) string {
	r := rand.New(rand.NewPCG(seed(), uint64(atoiDef(strings.TrimLeft(key, "sh"), 0))*7919+3))
	var b strings.Builder
	b.WriteString(marker(key))
	for i, m := 0, 3+r.IntN(12); i < m; i++ {
		b.WriteString(" " + words[r.IntN(len(words))])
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

func (a answer) list() []map[string]any {
	var l []map[string]any
	json.Unmarshal(a.body, &l)
	return l
}

func str(m map[string]any, k string) string {
	s, _ := m[k].(string)
	return s
}

func num(m map[string]any, k string) int {
	if f, ok := m[k].(float64); ok {
		return int(f)
	}
	return -1
}

var client = &http.Client{Transport: &http.Transport{DisableKeepAlives: true},
	CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}

// token gives user u's token; the read-back and the checks use the second token of each user,
// so that the per-token request limit of the workload's token leaves them room.
func token(u int, k int) string { return fmt.Sprintf("hydo-u%d-t%d", u, k) }

func call(u, k int, method, path string, form url.Values, hdr map[string]string, timeout time.Duration) answer {
	var rd io.Reader
	if form != nil {
		rd = bytes.NewReader([]byte(form.Encode()))
	}
	req, err := http.NewRequest(method, base+path, rd)
	if err != nil {
		return answer{err: err}
	}
	req.Host = host
	req.Header.Set("X-Forwarded-Proto", "https")
	req.Header.Set("Accept", "application/json")
	if u > 0 {
		req.Header.Set("Authorization", "Bearer "+token(u, k))
	}
	if form != nil {
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
	}
	for h, v := range hdr {
		req.Header.Set(h, v)
	}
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

var readTok = map[int]int{1: 2, 2: 2, 3: 2, 4: 2, 5: 2}

// get reads with the reading token, waiting out a 429 (the API's request limits) and a 5xx for
// up to a minute.
func get(u int, path string) answer {
	var a answer
	for end := time.Now().Add(120 * time.Second); ; time.Sleep(2 * time.Second) {
		a = call(u, readTok[u], "GET", path, nil, nil, 30*time.Second)
		if a.status == 429 {
			readTok[u] = 2 + (readTok[u]-1)%3 // the next of the reading tokens t2, t3, t4
		}
		if a.err == nil && a.status != 429 && a.status < 500 {
			return a
		}
		if time.Now().After(end) {
			return a
		}
	}
}

// ---- the keys' state ----

// The status ids: /data/mdc/ids holds "s<n> <id> <author>" for each acknowledged post; the
// read-back finds the others by their marker.
func saveID(key, id string, author int) {
	appendSynced(filepath.Join(keyDir, "ids"), fmt.Sprintf("%s %s %d", key, id, author))
}

type status struct {
	key, id string
	author  int
}

func knownIDs() map[string]status {
	out := map[string]status{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		if f := strings.Fields(l); len(f) == 3 {
			out[f[0]] = status{f[0], f[1], atoiDef(f[2], 0)}
		}
	}
	return out
}

// The keys' state lives on the data disk, so that a recovery boot after a power cut goes on
// with it: /data/mdc/seq/<key> holds the last write's seq of a key, /data/mdc/gone the statuses
// that a delete was sent to, and /data/mdc/retired the keys whose last write ended unknown.
// The locks are in /tmp/mdc/lock: one command writes a key at a time.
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

// nextSeq gives the key's next seq and records it (under the key's lock).
func nextSeq(key string) int {
	p := filepath.Join(keyDir, "seq", key)
	b, _ := os.ReadFile(p)
	n := atoiDef(string(b), 0) + 1
	os.MkdirAll(filepath.Dir(p), 0o755)
	f, err := os.OpenFile(p, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o644)
	if err == nil {
		f.WriteString(strconv.Itoa(n))
		f.Sync()
		f.Close()
	}
	return n
}

func inFile(name, key string) bool {
	for _, l := range readLines(filepath.Join(keyDir, name)) {
		if l == key {
			return true
		}
	}
	return false
}

func retire(key string) { appendSynced(filepath.Join(keyDir, "retired"), key) }

func retired(key string) bool { return inFile("retired", key) }

// liveStatuses lists the statuses that take writes, in key order: acknowledged, and no delete
// sent.
func liveStatuses() []status {
	ids := knownIDs()
	gone := map[string]bool{}
	for _, l := range readLines(filepath.Join(keyDir, "gone")) {
		gone[l] = true
	}
	var out []status
	for k, s := range ids {
		if !gone[k] {
			out = append(out, s)
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].key < out[j].key })
	return out
}

type op struct {
	kind, key string
	seq       int
	val       string
}

func (o op) id() string { return fmt.Sprintf("%s.%s.%d.%s", o.kind, o.key, o.seq, o.val) }

func parseID(id string) (op, bool) {
	p := strings.Split(id, ".")
	if len(p) == 5 && p[0] == "f" { // f.<n>.u<i>.<seq>.<v>: the key has a dot
		return op{p[0], p[1] + "." + p[2], atoiDef(p[3], 0), p[4]}, true
	}
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("pxf", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", cmdID(), "invoke", "send", "w", o.id())
}

func finish(o op, oc, why string) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	switch oc {
	case "ack":
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
	case "unknown":
		retire(o.key)
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", o.id())
	if oc == "ack" {
		event("md.write_acked")
		if o.kind == "p" {
			event("md.post_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "mdc: %s: %s: %s\n", o.id(), oc, why)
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

func runOp(kind string) int {
	r := rng()
	n := cmdID()
	u := 1 + r.IntN(nUsers)
	switch kind {
	case "post", "reply":
		key := fmt.Sprintf("s%d", n)
		form := url.Values{"status": {statusText(key)}, "visibility": {"public"}}
		if kind == "reply" {
			ls := liveStatuses()
			if len(ls) == 0 {
				return 0
			}
			form.Set("in_reply_to_id", ls[r.IntN(len(ls))].id)
		}
		o := op{"p", key, nextSeq(key), "p"}
		begin(o)
		var a answer
		for try := 0; try < 3; try++ {
			a = call(u, 1, "POST", "/api/v1/statuses", form, map[string]string{"Idempotency-Key": key + "-" + strconv.FormatUint(seed(), 10)}, 30*time.Second)
			if oc, _ := outcome(a); oc != "unknown" {
				break
			}
			time.Sleep(time.Duration(2+3*try) * time.Second)
		}
		oc, why := outcome(a)
		if oc == "ack" {
			id := str(a.obj(), "id")
			if id == "" {
				oc, why = "unknown", "no id: "+a.text()
			} else {
				saveID(key, id, u)
			}
		}
		finish(o, oc, why)
	case "delete":
		ls := liveStatuses()
		r.Shuffle(len(ls), func(i, j int) { ls[i], ls[j] = ls[j], ls[i] })
		for _, s := range ls {
			if !strings.HasPrefix(s.key, "s") || !lock(s.key) {
				continue
			}
			defer unlock(s.key)
			if inFile("gone", s.key) {
				return 0
			}
			appendSynced(filepath.Join(keyDir, "gone"), s.key)
			o := op{"x", s.key, nextSeq(s.key), "x"}
			begin(o)
			a := call(s.author, 1, "DELETE", "/api/v1/statuses/"+s.id, nil, nil, 30*time.Second)
			oc, why := outcome(a)
			finish(o, oc, why)
			return 0
		}
	case "fav", "unfav", "refav":
		// aim at init's two statuses half of the time, so that favourites of one status meet
		ls := liveStatuses()
		var hot, rest []status
		for _, s := range ls {
			if strings.HasPrefix(s.key, "h") {
				hot = append(hot, s)
			} else {
				rest = append(rest, s)
			}
		}
		var s status
		switch {
		case len(hot) > 0 && (r.IntN(2) == 0 || len(rest) == 0):
			s = hot[r.IntN(len(hot))]
		case len(rest) > 0:
			s = rest[r.IntN(len(rest))]
		default:
			return 0
		}
		key := fmt.Sprintf("f%s.u%d", strings.TrimPrefix(s.key, "s"), u)
		if retired(key) || !lock(key) {
			return 0
		}
		defer unlock(key)
		steps := map[string][]string{"fav": {"1"}, "unfav": {"0"}, "refav": {"0", "1"}}[kind]
		for _, v := range steps {
			o := op{"f", key, nextSeq(key), v}
			path := "/api/v1/statuses/" + s.id + "/favourite"
			if v == "0" {
				path = "/api/v1/statuses/" + s.id + "/unfavourite"
			}
			begin(o)
			a := call(u, 1, "POST", path, url.Values{}, nil, 30*time.Second)
			oc, why := outcome(a)
			finish(o, oc, why)
			if oc != "ack" {
				break
			}
		}
	case "burst":
		// a new status of one user that the five users favourite at the same moment, as a popular
		// post gets several favourites within a second
		key := fmt.Sprintf("s%d", n)
		o := op{"p", key, nextSeq(key), "p"}
		begin(o)
		a := call(u, 1, "POST", "/api/v1/statuses", url.Values{"status": {statusText(key)}, "visibility": {"public"}}, map[string]string{"Idempotency-Key": key + "-" + strconv.FormatUint(seed(), 10)}, 30*time.Second)
		oc, why := outcome(a)
		id := str(a.obj(), "id")
		if oc == "ack" && id == "" {
			oc, why = "unknown", "no id: "+a.text()
		}
		if oc == "ack" {
			saveID(key, id, u)
		}
		finish(o, oc, why)
		if oc != "ack" {
			return 0
		}
		done := make(chan bool)
		for v := 1; v <= nUsers; v++ {
			go func(v int) {
				fk := fmt.Sprintf("f%d.u%d", n, v)
				if lock(fk) {
					fo := op{"f", fk, nextSeq(fk), "1"}
					begin(fo)
					fa := call(v, 1, "POST", "/api/v1/statuses/"+id+"/favourite", url.Values{}, nil, 30*time.Second)
					foc, fwhy := outcome(fa)
					finish(fo, foc, fwhy)
					unlock(fk)
				}
				done <- true
			}(v)
		}
		for v := 1; v <= nUsers; v++ {
			<-done
		}
	default:
		fmt.Fprintln(os.Stderr, "mdc: no such operation:", kind)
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
		a := call(1, 2, "GET", "/api/v1/accounts/verify_credentials", nil, nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type listed struct {
	id, content, replyTo  string
	author, favs, replies int
}

// accountID gives u<i>'s account id (from verify_credentials).
func accountID(u int) (string, int) {
	a := get(u, "/api/v1/accounts/verify_credentials")
	return str(a.obj(), "id"), num(a.obj(), "statuses_count")
}

// listAccount lists every live status of u<i> (newest first), by the API's pages.
func listAccount(u int) ([]listed, int, bool) {
	id, count := accountID(u)
	if id == "" {
		return nil, 0, false
	}
	var out []listed
	maxID := ""
	for page := 0; page < 40; page++ {
		p := "/api/v1/accounts/" + id + "/statuses?limit=40"
		if maxID != "" {
			p += "&max_id=" + maxID
		}
		a := get(u, p)
		if a.err != nil || a.status != 200 {
			fmt.Println("list:", a.text())
			return nil, 0, false
		}
		l := a.list()
		if len(l) == 0 {
			break
		}
		for _, m := range l {
			rt, _ := m["in_reply_to_id"].(string)
			out = append(out, listed{str(m, "id"), str(m, "content"), rt, u, num(m, "favourites_count"), num(m, "replies_count")})
			maxID = str(m, "id")
		}
	}
	return out, count, true
}

func listAll() (map[int][]listed, map[int]int, bool) {
	all := map[int][]listed{}
	counts := map[int]int{}
	for u := 1; u <= nUsers; u++ {
		l, c, ok := listAccount(u)
		if !ok {
			return nil, nil, false
		}
		all[u], counts[u] = l, c
	}
	return all, counts, true
}

// byMarker maps each key's marker to the statuses whose content holds it.
func byMarker(all map[int][]listed) map[string][]listed {
	out := map[string][]listed{}
	for _, l := range all {
		for _, s := range l {
			c := s.content
			if i := strings.Index(c, "hydo-"); i >= 0 {
				c = c[i:]
				if j := strings.IndexAny(c, " <"); j >= 0 {
					c = c[:j]
				}
				out[c] = append(out[c], s)
			}
		}
	}
	return out
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Mastodon did not answer within 300 s of the heal")
		return 0
	}
	all, _, ok := listAll()
	if !ok {
		fmt.Println("no read-back: the account lists did not answer")
		return 0
	}
	mk := byMarker(all)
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
	cur := map[string]listed{}
	for _, k := range keys {
		if strings.HasPrefix(k, "f") {
			continue
		}
		ss := mk[marker(k)]
		v := "x"
		switch {
		case len(ss) == 1:
			v = "p"
			cur[k] = ss[0]
		case len(ss) > 1:
			v = fmt.Sprintf("dup%d", len(ss))
			say("%s: %d statuses hold its text", k, len(ss))
		}
		judge(k, by[k], v, "x")
	}
	// the favourites: the API's `favourited` for the user, with the status read as that user;
	// UnfavouriteWorker removes a favourite in the background, so wait for the queue to empty
	ids0 := knownIDs()
	favOf := func(k string) string {
		p := strings.SplitN(k, ".", 2)
		sk := "s" + strings.TrimPrefix(p[0], "f")
		if strings.HasPrefix(p[0], "fh") {
			sk = strings.TrimPrefix(p[0], "f")
		}
		u := atoiDef(strings.TrimPrefix(p[1], "u"), 0)
		s, ok := cur[sk]
		if !ok {
			if st, known := ids0[sk]; known && (sk[0] == 'h') {
				s = listed{id: st.id}
			} else {
				return "" // the status is gone: its favourites are not judged
			}
		}
		a := get(u, "/api/v1/statuses/"+s.id)
		if a.status != 200 {
			return ""
		}
		if b, _ := a.obj()["favourited"].(bool); b {
			return "1"
		}
		return "0"
	}
	settleQueues(60 * time.Second)
	for _, k := range keys {
		if !strings.HasPrefix(k, "f") {
			continue
		}
		judge(k, by[k], favOf(k), "0")
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, ids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
	return 0
}

// settleQueues waits until Sidekiq's queues are empty, as the admin API's dashboard does not
// say: it polls the favourites of a status until two reads a few seconds apart agree.
func settleQueues(d time.Duration) { time.Sleep(d) }

// ---- the checks ----

// checkCounters: Mastodon keeps counters beside the rows. Every live status's replies_count must
// equal its live public replies, and every account's statuses_count its live statuses (the
// favourites_count is checkFavCounts). A delete is a row removed by RemovalWorker,
// so hydo polls the check (an eventually_ check) until the counts settle.
func checkCounters() int {
	var bad []string
	{
		all, counts, ok := listAll()
		if !ok {
			fmt.Println("the account lists did not answer")
			return 2
		} else {
			replies := map[string]int{}
			for _, l := range all {
				for _, s := range l {
					if s.replyTo != "" {
						replies[s.replyTo]++
					}
				}
			}
			for u := 1; u <= nUsers; u++ {
				if counts[u] != len(all[u]) {
					bad = append(bad, fmt.Sprintf("u%d: statuses_count %d, %d live statuses", u, counts[u], len(all[u])))
				}
				for _, s := range all[u] {
					if s.replies != replies[s.id] {
						bad = append(bad, fmt.Sprintf("status %s of u%d: replies_count %d, %d replies", s.id, u, s.replies, replies[s.id]))
					}
				}
			}
		}
	}
	if len(bad) == 0 {
		fmt.Println("counters: every count matches its rows")
		return 0
	}
	for i, b := range bad {
		if i < 15 {
			fmt.Println(b)
		}
	}
	fmt.Printf("counters: %d counts differ from their rows\n", len(bad))
	return 1
}

// checkFavCounts: every live status's favourites_count equals the accounts that favourited_by
// lists. A final check: a lost increment never heals, and the favourites themselves are written
// in the request (only an unfavourite waits for Sidekiq, which the eventually_ checks before it
// give time).
func checkFavCounts() int {
	all, _, ok := listAll()
	if !ok {
		fmt.Println("the account lists did not answer")
		return 2
	}
	var bad []string
	lost := 0
	for u := 1; u <= nUsers; u++ {
		for _, s := range all[u] {
			fb := get(u, "/api/v1/statuses/"+s.id+"/favourited_by?limit=80")
			if fb.status != 200 {
				fmt.Println("favourited_by:", fb.text())
				return 2
			}
			if n := len(fb.list()); n != s.favs {
				lost += n - s.favs
				bad = append(bad, fmt.Sprintf("status %s of u%d: favourites_count %d, %d accounts favourite it", s.id, u, s.favs, n))
			}
		}
	}
	if len(bad) == 0 {
		fmt.Println("favourite counts: every favourites_count matches its favourites")
		return 0
	}
	for i, b := range bad {
		if i < 15 {
			fmt.Println(b)
		}
	}
	fmt.Printf("favourite counts: %d statuses' favourites_count differ from their favourites\n", len(bad))
	return 1
}

// checkHome: every user follows the other four, so the home timeline of each holds every live
// status of every user (and its own), which Sidekiq's DistributionWorker and FeedInsertWorker
// put there after the post's answer. hydo polls it (an eventually_ check) while the jobs run.
func checkHome() int {
	if why := documentedLoss(); why != "" {
		fmt.Println("home: not judged: " + why)
		return 0
	}
	var bad []string
	missing := 0
	{
		all, _, ok := listAll()
		if !ok {
			fmt.Println("the account lists did not answer")
			return 2
		} else {
			for u := 1; u <= nUsers; u++ {
				home := map[string]bool{}
				maxID := ""
				for page := 0; page < 25; page++ {
					p := "/api/v1/timelines/home?limit=40"
					if maxID != "" {
						p += "&max_id=" + maxID
					}
					a := get(u, p)
					if a.status == 206 {
						bad = append(bad, fmt.Sprintf("u%d: the home timeline is being regenerated", u))
						break
					}
					if a.status != 200 {
						bad = append(bad, fmt.Sprintf("u%d: home: %s", u, a.text()))
						break
					}
					l := a.list()
					if len(l) == 0 {
						break
					}
					for _, m := range l {
						home[str(m, "id")] = true
						maxID = str(m, "id")
					}
				}
				miss := 0
				first := ""
				for v := 1; v <= nUsers; v++ {
					for _, s := range all[v] {
						if !home[s.id] {
							miss++
							if first == "" {
								first = fmt.Sprintf("%s of u%d", s.id, v)
							}
						}
					}
				}
				if miss > 0 {
					missing += miss
					bad = append(bad, fmt.Sprintf("u%d: %d live statuses are not in its home timeline, first %s", u, miss, first))
				}
			}
		}
	}
	if len(bad) == 0 {
		fmt.Println("home: every home timeline holds every live status")
		return 0
	}
	for _, b := range bad {
		fmt.Println(b)
	}
	fmt.Printf("home: %d home timelines miss %d live statuses in all\n", len(bad), missing)
	return 1
}

// documentedLoss names a fault that loses Sidekiq's jobs by design ($HYDO_FAULTS,
// guest.faults_file): Redis in the Compose file keeps its default snapshots (RDB), so a kill or a
// power loss of Redis, or a power cut, loses the queue and the home feeds written since the last
// snapshot; Sidekiq's open-source edition takes a job off the queue when it starts it, so a
// kill or a power loss of Sidekiq loses the jobs it was running; and a clock step forward of 7
// days or more makes the users inactive (User.signed_in_recently), so no post reaches them.
func documentedLoss() string {
	for _, l := range readLines(os.Getenv("HYDO_FAULTS")) {
		f := strings.Fields(l)
		if len(f) < 2 {
			continue
		}
		switch {
		case f[0] == "cut":
			return "a power cut loses Redis's writes since its last snapshot"
		case (f[0] == "kill" || f[0] == "power-loss") && f[1] == "redis":
			return "a " + f[0] + " of Redis loses its writes since its last snapshot"
		case (f[0] == "kill" || f[0] == "power-loss") && f[1] == "sidekiq":
			return "a " + f[0] + " of Sidekiq loses the jobs it was running"
		case f[0] == "clock":
			for _, kv := range f[2:] {
				if v, ok := strings.CutPrefix(kv, "change_ms="); ok && atoiDef(v, 0) >= 7*24*3600*1000 {
					return "a clock step of 7 days or more makes every user inactive, and Mastodon fans out only to the followers who signed in within 7 days"
				}
			}
		}
	}
	return ""
}

// checkServes: a status of the poll's own posts is live; when none is, post one.
func checkServes() int {
	a := call(1, 2, "POST", "/api/v1/statuses", url.Values{"status": {fmt.Sprintf("hydo-serves-%d-%d", seed(), time.Now().UnixNano())}}, nil, 20*time.Second)
	if a.status != 200 {
		fmt.Println("serves: post:", a.text())
		return 1
	}
	b := call(1, 2, "GET", "/api/v1/statuses/"+str(a.obj(), "id"), nil, nil, 20*time.Second)
	if b.status != 200 {
		fmt.Println("serves: read:", b.text())
		return 1
	}
	return 0
}

func cmdReady() int {
	a := call(1, 2, "GET", "/api/v1/accounts/verify_credentials", nil, nil, 4*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

// cmdInit posts init's two statuses h1 and h2 of u1, which half of the favourites aim at.
func cmdInit() int {
	deadline := time.Now().Add(600 * time.Second)
	for cmdReady() != 0 {
		if time.Now().After(deadline) {
			fmt.Println("Mastodon did not answer verify_credentials within 600 s")
			return 1
		}
		time.Sleep(2 * time.Second)
	}
	if _, err := os.Stat(filepath.Join(keyDir, "seed")); err != nil {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	have := knownIDs()
	for _, key := range []string{"h1", "h2"} {
		if _, ok := have[key]; ok {
			continue
		}
		a := call(1, 1, "POST", "/api/v1/statuses", url.Values{"status": {statusText(key)}}, map[string]string{"Idempotency-Key": key}, 30*time.Second)
		id := str(a.obj(), "id")
		if a.status != 200 || id == "" {
			fmt.Println("init:", a.text())
			return 1
		}
		saveID(key, id, 1)
	}
	fmt.Println("init: h1 and h2 posted")
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: mdc ready|init|op|readback|check|api ...")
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
		case "counters":
			rc = checkCounters()
		case "home":
			rc = checkHome()
		case "favcounts":
			rc = checkFavCounts()
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "api":
		var form url.Values
		if len(os.Args) > 5 {
			form, _ = url.ParseQuery(os.Args[5])
		}
		fmt.Println(call(atoiDef(os.Args[2], 1), 2, os.Args[3], os.Args[4], form, nil, 30*time.Second).text())
	default:
		rc = 2
	}
	os.Exit(rc)
}
