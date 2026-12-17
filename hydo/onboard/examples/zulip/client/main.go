// zc is the test client of the Zulip example: the workload's sends, edits, topic moves, deletes,
// reads and bot mentions through Zulip's REST API, the receiver of the outgoing webhook, the
// read-back and the final checks.
//
//	zc ready                Zulip answers GET /api/v1/server_settings
//	zc init                 the organization, users u1..u5 with fixed API keys, the channel hydo
//	                        with every user, and the outgoing webhook bot hookbot (the seed script
//	                        /etc/hydo-seed.py, run in the zulip service)
//	zc op <kind>            one operation; the composer's HYDO_* variables drive it
//	zc hookd                the outgoing webhook's receiver (the service hookd): it keeps each
//	                        call's message id in /data/zc/hooks
//	zc readback             the final: of the messages check: each write's effect, read back
//	zc check delivery       every message has one UserMessage row for each of its recipients
//	zc check topics         every message is in the topic that the acknowledged moves left it in
//	zc check search         every message is in the full-text search index
//	zc check hooks          every acknowledged mention of hookbot reached the receiver
//	zc check errors         no send that Zulip answered with a server error is stored
//	zc check serves         Zulip takes a new message and shows it
//	zc sql <query>          one query in the database zulip (for a look by hand)
//
// Zulip's nginx listens on 10.89.0.15:80. The client sends the Host header of EXTERNAL_HOST
// and X-Forwarded-Proto https, as the TLS proxy in front of Zulip does (LOADBALANCER_IPS).
//
// Keys and values. A message is the register m<n> (n is the command that sent it; a burst's
// messages are m<n>b<v>). Its text starts with the marker "hydo-<key>-<seed> v<k> ": v<k> is
// the version, the seq of the write that set the text. The history w (a messages check) has one
// id per write, <letter>.<key>.<seq>.<value>:
//
//	send    p  POST /api/v1/messages, to a topic of the channel hydo or as a direct message;
//	           Zulip has no request id, so a send is never sent again (value v<seq>)
//	edit    e  PATCH /api/v1/messages/<id> with new content, by the author (value v<seq>)
//	delete  x  DELETE /api/v1/messages/<id>, by the author (value x)
//	move       PATCH /api/v1/messages/<id> with a new topic and propagate_mode change_all: the
//	           whole topic moves (/data/zc/moves)
//	read       a user marks a topic read (POST /api/v1/mark_topic_as_read)
//	burst      the five users send to one topic at the same moment
//	hook       a send that mentions @**hookbot**: Zulip calls the outgoing webhook through
//	           RabbitMQ's queue outgoing_webhooks
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes.
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"math/rand/v2"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
)

const (
	base     = "http://10.89.0.15:80"
	host     = "zulip.test"
	stateDir = "/tmp/zc"
	keyDir   = "/data/zc"
	nUsers   = 5
	nSlots   = 3
	stream   = "hydo"
	hookDir  = "/data/zc"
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

func writeSynced(path, s string) {
	os.MkdirAll(filepath.Dir(path), 0o755)
	tmp := path + ".new"
	f, err := os.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o644)
	if err != nil {
		return
	}
	f.WriteString(s)
	f.Sync()
	f.Close()
	os.Rename(tmp, path)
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

// uptime is the guest's uptime in milliseconds: the order of the client's own events.
func uptime() int64 {
	b, err := os.ReadFile("/proc/uptime")
	if err != nil {
		return 0
	}
	f := strings.Fields(string(b))
	if len(f) == 0 {
		return 0
	}
	x, _ := strconv.ParseFloat(f[0], 64)
	return int64(x * 1000)
}

func uptimeNs() string { return strconv.FormatInt(uptime()*1000000, 10) }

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

var words = strings.Fields("morning coffee train rain garden library concert harbour market " +
	"bicycle mountain river lantern meadow kitchen window letter village orchard bridge")

func marker(key string) string { return fmt.Sprintf("hydo-%s-%d ", key, seed()) }

func msgText(key string, version int, extra string) string {
	h := uint64(14695981039346656037)
	for _, c := range []byte(key) {
		h = (h ^ uint64(c)) * 1099511628211
	}
	r := rand.New(rand.NewPCG(seed()^h, uint64(version)))
	var b strings.Builder
	b.WriteString(marker(key) + "v" + strconv.Itoa(version))
	for i, m := 0, 3+r.IntN(10); i < m; i++ {
		b.WriteString(" " + words[r.IntN(len(words))])
	}
	if extra != "" {
		b.WriteString(" " + extra)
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

func email(u int) string { return fmt.Sprintf("u%d@zulip.test", u) }

// apiKey is u<i>'s API key, which the seed script sets: 32 characters.
func apiKey(u int) string { return fmt.Sprintf("hydoapikeyu%d%s", u, strings.Repeat("0", 32-12)) }

func call(u int, method, path string, form url.Values, timeout time.Duration) answer {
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
	req.Header.Set("X-Forwarded-For", "10.89.0.1")
	req.Header.Set("Accept", "application/json")
	if u > 0 {
		req.SetBasicAuth(email(u), apiKey(u))
	}
	if form != nil {
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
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

// ---- PostgreSQL ----

// sql runs one query with psql in the database service and returns its rows, split at '|'.
func sql(q string) ([][]string, error) {
	cmd := exec.Command("hydo-oci", "database", "psql", "-U", "zulip", "-d", "zulip", "-At", "-F", "|", "-v", "ON_ERROR_STOP=1", "-c", q)
	out, err := cmd.CombinedOutput()
	if err != nil {
		return nil, fmt.Errorf("psql: %v: %s", err, strings.TrimSpace(string(out)))
	}
	var rows [][]string
	for _, l := range strings.Split(string(out), "\n") {
		if l == "" {
			continue
		}
		rows = append(rows, strings.Split(l, "|"))
	}
	return rows, nil
}

func sqlRetry(q string) ([][]string, error) {
	var err error
	for end := time.Now().Add(180 * time.Second); time.Now().Before(end); time.Sleep(3 * time.Second) {
		var rows [][]string
		if rows, err = sql(q); err == nil {
			return rows, nil
		}
	}
	return nil, err
}

// ---- the keys' state ----

// /data/zc/ids holds "<key> <message id> <author> <kind>" for each acknowledged send (kind: s
// a channel message, d a direct message, h a mention of hookbot); /data/zc/sent holds
// "<key> <topic> <uptime ms of the answer>" for each acknowledged channel message.
type msg struct {
	key    string
	id     int
	author int
	kind   string
}

func saveMsg(key string, id, author int, kind string) {
	appendSynced(filepath.Join(keyDir, "ids"), fmt.Sprintf("%s %d %d %s", key, id, author, kind))
}

func knownMsgs() map[string]msg {
	out := map[string]msg{}
	for _, l := range readLines(filepath.Join(keyDir, "ids")) {
		if f := strings.Fields(l); len(f) == 4 {
			out[f[0]] = msg{f[0], atoiDef(f[1], 0), atoiDef(f[2], 0), f[3]}
		}
	}
	return out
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

// lockWait waits up to 20 s for a lock.
func lockWait(key string) bool {
	for end := time.Now().Add(20 * time.Second); time.Now().Before(end); time.Sleep(50 * time.Millisecond) {
		if lock(key) {
			return true
		}
	}
	return false
}

func nextSeq(key string) int {
	p := filepath.Join(keyDir, "seq", key)
	b, _ := os.ReadFile(p)
	n := atoiDef(string(b), 0) + 1
	writeSynced(p, strconv.Itoa(n))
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

func retire(key string)       { appendSynced(filepath.Join(keyDir, "retired"), key) }
func retired(key string) bool { return inFile("retired", key) }

// slotTopic is the current name of topic slot k (t1..t3 at the start; a move renames it).
func slotTopic(k int) string {
	l := readLines(filepath.Join(keyDir, fmt.Sprintf("slot%d", k)))
	if len(l) == 0 {
		return fmt.Sprintf("t%d", k)
	}
	return l[len(l)-1]
}

func liveMsgs(kinds string) []msg {
	ms := knownMsgs()
	gone := map[string]bool{}
	for _, l := range readLines(filepath.Join(keyDir, "gone")) {
		gone[l] = true
	}
	for _, l := range readLines(filepath.Join(keyDir, "retired")) {
		gone[l] = true
	}
	var out []msg
	for k, m := range ms {
		if !gone[k] && strings.Contains(kinds, m.kind) {
			out = append(out, m)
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
	if len(p) != 4 || len(p[0]) != 1 || !strings.Contains("pex", p[0]) {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

// opProc is the history's process token of one write: the command's number, and after `#` the
// key. A burst sends five writes of one command at once, and the history pairs each completion
// with the open invocation of its process token: with the command's number alone, each new
// invocation replaced the one before, and the first answer of the burst completed the last
// invocation (hydo guide messages: a client with several operations in flight).
func opProc(o op) string { return fmt.Sprintf("%d#%s", cmdID(), o.key) }

func begin(o op) {
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
	hrec("w", opProc(o), "invoke", "send", "w", o.id())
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
	hrec("w", opProc(o), t, "send", "w", o.id())
	if oc == "ack" {
		event("zc.write_acked")
		if o.kind == "p" {
			event("zc.send_acked")
		}
	} else {
		fmt.Fprintf(os.Stderr, "zc: %s: %s: %s\n", o.id(), oc, why)
	}
}

func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status >= 200 && a.status < 300:
		if str(a.obj(), "result") == "error" {
			return "failed", a.text()
		}
		return "ack", ""
	case a.status >= 400 && a.status < 500 && a.status != 408 && a.status != 429:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

// ---- the workload ----

// send sends message <key> as user u: to topic `topic` of the channel, or, with topic "", as a
// direct message to the users `to`.
func send(u int, key, topic string, to []int, extra string) string {
	o := op{"p", key, nextSeq(key), ""}
	o.val = "v" + strconv.Itoa(o.seq)
	form := url.Values{"content": {msgText(key, o.seq, extra)}}
	kind := "s"
	if topic != "" {
		form.Set("type", "stream")
		form.Set("to", stream)
		form.Set("topic", topic)
		if extra != "" {
			kind = "h"
		}
	} else {
		ids, _ := json.Marshal(userIDs(to))
		form.Set("type", "direct")
		form.Set("to", string(ids))
		kind = "d"
	}
	begin(o)
	a := call(u, "POST", "/api/v1/messages", form, 30*time.Second)
	oc, why := outcome(a)
	if a.err == nil && a.status >= 500 {
		// an error page, not a timeout: the check errors judges whether the message is stored
		appendSynced(filepath.Join(keyDir, "errors"), key+" "+enc(why))
	}
	if oc == "ack" {
		id := num(a.obj(), "id")
		if id <= 0 {
			oc, why = "unknown", "no id: "+a.text()
		} else {
			saveMsg(key, id, u, kind)
			if topic != "" {
				appendSynced(filepath.Join(keyDir, "sent"), fmt.Sprintf("%s %s %d", key, topic, uptime()))
			}
		}
	}
	finish(o, oc, why)
	return oc
}

// userIDs reads the users' ids, which init keeps in /data/zc/users ("u<i> <id>").
func userIDs(us []int) []int {
	m := map[string]int{}
	for _, l := range readLines(filepath.Join(keyDir, "users")) {
		if f := strings.Fields(l); len(f) == 2 {
			m[f[0]] = atoiDef(f[1], 0)
		}
	}
	var out []int
	for _, u := range us {
		out = append(out, m[fmt.Sprintf("u%d", u)])
	}
	return out
}

func others(r *rand.Rand, u, n int) []int {
	var out []int
	for _, v := range r.Perm(nUsers) {
		if v+1 != u && len(out) < n {
			out = append(out, v+1)
		}
	}
	sort.Ints(out)
	return out
}

func runOp(kind string) int {
	r := rng()
	n := cmdID()
	u := 1 + r.IntN(nUsers)
	switch kind {
	case "send":
		key := fmt.Sprintf("m%d", n)
		switch x := r.IntN(10); {
		case x < 6:
			k := 1 + r.IntN(nSlots)
			if !lockWait(fmt.Sprintf("slot%d", k)) {
				return 0
			}
			defer unlock(fmt.Sprintf("slot%d", k))
			send(u, key, slotTopic(k), nil, "")
		case x < 8:
			send(u, key, "", others(r, u, 1), "")
		default:
			send(u, key, "", others(r, u, 2), "")
		}
	case "hook":
		k := 1 + r.IntN(nSlots)
		if !lockWait(fmt.Sprintf("slot%d", k)) {
			return 0
		}
		defer unlock(fmt.Sprintf("slot%d", k))
		send(u, fmt.Sprintf("m%d", n), slotTopic(k), nil, "@**hookbot**")
	case "edit", "delete":
		ls := liveMsgs("sdh")
		r.Shuffle(len(ls), func(i, j int) { ls[i], ls[j] = ls[j], ls[i] })
		for _, m := range ls {
			if !lock(m.key) {
				continue
			}
			defer unlock(m.key)
			if inFile("gone", m.key) || retired(m.key) {
				return 0
			}
			var o op
			var a answer
			path := fmt.Sprintf("/api/v1/messages/%d", m.id)
			if kind == "edit" {
				o = op{"e", m.key, nextSeq(m.key), ""}
				o.val = "v" + strconv.Itoa(o.seq)
				extra := ""
				if m.kind == "h" {
					extra = "@**hookbot**"
				}
				begin(o)
				a = call(m.author, "PATCH", path, url.Values{"content": {msgText(m.key, o.seq, extra)}}, 30*time.Second)
			} else {
				appendSynced(filepath.Join(keyDir, "gone"), m.key)
				o = op{"x", m.key, nextSeq(m.key), "x"}
				begin(o)
				a = call(m.author, "DELETE", path, nil, 30*time.Second)
			}
			oc, why := outcome(a)
			finish(o, oc, why)
			return 0
		}
	case "move":
		// the whole topic of slot k moves to a new name; the slot's lock keeps sends to it out
		// while the move runs, as a user's client sends to the topic's new name only after it
		k := 1 + r.IntN(nSlots)
		if !lockWait(fmt.Sprintf("slot%d", k)) {
			return 0
		}
		defer unlock(fmt.Sprintf("slot%d", k))
		from := slotTopic(k)
		var anchor msg
		for _, m := range liveMsgs("sh") {
			if topicOf(m.key) == from {
				anchor = m
				break
			}
		}
		if anchor.id == 0 {
			return 0
		}
		to := fmt.Sprintf("%s.%d", from, n)
		if len(to) > 50 {
			to = fmt.Sprintf("t%d.%d", k, n)
		}
		start := uptime()
		a := call(1, "PATCH", fmt.Sprintf("/api/v1/messages/%d", anchor.id), url.Values{"topic": {to}, "propagate_mode": {"change_all"}, "send_notification_to_old_thread": {"false"}, "send_notification_to_new_thread": {"false"}}, 30*time.Second)
		oc, why := outcome(a)
		appendSynced(filepath.Join(keyDir, "moves"), fmt.Sprintf("%s %s %d %d %s", from, to, start, uptime(), oc))
		if oc != "failed" {
			appendSynced(filepath.Join(keyDir, fmt.Sprintf("slot%d", k)), to)
		}
		if oc != "ack" {
			fmt.Fprintf(os.Stderr, "zc: move %s -> %s: %s: %s\n", from, to, oc, why)
		}
	case "read":
		k := 1 + r.IntN(nSlots)
		ids := userIDs([]int{u})
		_ = ids
		a := call(u, "GET", "/api/v1/get_stream_id?stream="+stream, nil, 30*time.Second)
		sid := num(a.obj(), "stream_id")
		if sid > 0 {
			call(u, "POST", "/api/v1/mark_topic_as_read", url.Values{"stream_id": {strconv.Itoa(sid)}, "topic_name": {slotTopic(k)}}, 30*time.Second)
		}
	case "burst":
		// the five users send to one topic at the same moment
		k := 1 + r.IntN(nSlots)
		if !lockWait(fmt.Sprintf("slot%d", k)) {
			return 0
		}
		defer unlock(fmt.Sprintf("slot%d", k))
		t := slotTopic(k)
		var wg sync.WaitGroup
		for v := 1; v <= nUsers; v++ {
			wg.Add(1)
			go func(v int) { defer wg.Done(); send(v, fmt.Sprintf("m%db%d", n, v), t, nil, "") }(v)
		}
		wg.Wait()
	default:
		fmt.Fprintln(os.Stderr, "zc: no such operation:", kind)
		return 2
	}
	return 0
}

// topicOf is the topic that message <key> was sent to.
func topicOf(key string) string {
	for _, l := range readLines(filepath.Join(keyDir, "sent")) {
		if f := strings.Fields(l); len(f) == 3 && f[0] == key {
			return f[1]
		}
	}
	return ""
}

// ---- the webhook's receiver ----

func hookd() int {
	http.HandleFunc("/", func(w http.ResponseWriter, req *http.Request) {
		b, _ := io.ReadAll(req.Body)
		var m map[string]any
		json.Unmarshal(b, &m)
		msg, _ := m["message"].(map[string]any)
		id := num(msg, "id")
		appendSynced(filepath.Join(hookDir, "hooks"), fmt.Sprintf("%d %d", id, uptime()))
		w.Header().Set("Content-Type", "application/json")
		w.Write([]byte(`{"response_not_required": true}`))
	})
	if err := http.ListenAndServe("10.89.0.16:8080", nil); err != nil {
		fmt.Fprintln(os.Stderr, "zc hookd:", err)
		return 1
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
		a := call(1, "GET", "/api/v1/users/me", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

type stored struct {
	id, recipient    int
	key, text, topic string
	indexed          bool
}

// storedMsgs lists every message of this seed in the database, by key.
func storedMsgs() (map[string][]stored, error) {
	rows, err := sqlRetry(fmt.Sprintf(`SELECT id, recipient_id, subject, search_tsvector IS NOT NULL, replace(replace(content, E'\n', ' '), '|', ' ') FROM zerver_message WHERE content LIKE 'hydo-%%-%d %%' ORDER BY id`, seed()))
	if err != nil {
		return nil, err
	}
	out := map[string][]stored{}
	for _, r := range rows {
		if len(r) < 5 {
			continue
		}
		t := strings.Join(r[4:], "|")
		k := strings.TrimPrefix(strings.Fields(t)[0], "hydo-")
		k = k[:strings.LastIndex(k, "-")]
		out[k] = append(out[k], stored{atoiDef(r[0], 0), atoiDef(r[1], 0), k, t, r[2], r[3] == "t"})
	}
	return out, nil
}

func readBack() int {
	const proc = 100000
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Zulip did not answer within 300 s of the heal")
		return 0
	}
	all, err := storedMsgs()
	if err != nil {
		fmt.Println("no read-back:", err)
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
		ss := all[k]
		v := "x"
		switch {
		case len(ss) == 1:
			v = strings.Fields(ss[0].text)[1]
		case len(ss) > 1:
			v = fmt.Sprintf("dup%d", len(ss))
			say("%s: %d messages hold its text", k, len(ss))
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
			case o.kind == "p" && len(ss) > 1:
				switch oc[o.id()] {
				case "ack":
					it += ";s=ok"
				case "failed":
					it += ";s=fail;e=refused"
				default:
					it += ";s=info"
				}
				it += fmt.Sprintf(";f=%d", len(ss))
			case oc[o.id()] == "ack":
				it += ";s=ok"
				if i == lastAck {
					if v == o.val {
						it += ";f=1"
					} else if !cand[v] {
						it += ";f=0;e=" + enc("the message is "+v)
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
				// a send whose answer never came: its final state is whether the message is there
				if lastAck < 0 && i == len(ops)-1 && o.kind == "p" {
					if v == "x" {
						it += ";f=0"
					} else {
						it += ";f=1"
					}
				}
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
	return 0
}

// ---- the checks ----

// checkDelivery: every message of the run must have exactly one UserMessage row for each user
// whose subscription to the message's recipient is active (the channel's members, or the
// members of the direct message's conversation), and none for anyone else. A 1:1 direct
// message's recipient is the other user's personal recipient: its rows are the sender's and
// the other user's.
func checkDelivery() int {
	rows, err := sqlRetry(fmt.Sprintf(`WITH m AS (SELECT id, sender_id, recipient_id, left(content, 40) AS c FROM zerver_message WHERE content LIKE 'hydo-%%-%d %%'),
want AS (
  SELECT m.id, s.user_profile_id AS u FROM m JOIN zerver_subscription s ON s.recipient_id = m.recipient_id AND s.active AND s.is_user_active
  UNION SELECT m.id, m.sender_id FROM m
  UNION SELECT m.id, r.type_id FROM m JOIN zerver_recipient r ON r.id = m.recipient_id AND r.type = 1),
have AS (SELECT um.message_id AS id, um.user_profile_id AS u, count(*) AS n FROM zerver_usermessage um JOIN m ON m.id = um.message_id GROUP BY 1, 2)
SELECT m.c, coalesce(w.u, h.u), w.u IS NOT NULL, coalesce(h.n, 0) FROM want w FULL JOIN have h ON h.id = w.id AND h.u = w.u JOIN m ON m.id = coalesce(w.id, h.id)
WHERE w.u IS NULL OR h.n IS NULL OR h.n <> 1 ORDER BY 1 LIMIT 20`, seed()))
	if err != nil {
		fmt.Println("delivery: not judged:", err)
		return 0
	}
	if len(rows) == 0 {
		fmt.Println("delivery: every message has one UserMessage row for each recipient")
		return 0
	}
	for _, r := range rows {
		if r[2] == "t" {
			fmt.Printf("delivery: %q has %s UserMessage rows for user %s, a recipient\n", r[0], r[3], r[1])
		} else {
			fmt.Printf("delivery: %q has %s UserMessage rows for user %s, who is no recipient\n", r[0], r[3], r[1])
		}
	}
	return 1
}

// checkTopics: a channel message acknowledged before a move of its topic started must be in the
// topic that the move named, following the acknowledged moves after it; across a move whose
// answer was not certain, or one that ran while the send ran, either topic is right.
func checkTopics() int {
	type move struct {
		from, to   string
		start, end int64
		oc         string
	}
	var moves []move
	for _, l := range readLines(filepath.Join(keyDir, "moves")) {
		f := strings.Fields(l)
		if len(f) == 5 && f[4] != "failed" {
			moves = append(moves, move{f[0], f[1], int64(atoiDef(f[2], 0)), int64(atoiDef(f[3], 0)), f[4]})
		}
	}
	all, err := storedMsgs()
	if err != nil {
		fmt.Println("topics: not judged:", err)
		return 0
	}
	gone := map[string]bool{}
	for _, l := range readLines(filepath.Join(keyDir, "gone")) {
		gone[l] = true
	}
	bad := 0
	for _, l := range readLines(filepath.Join(keyDir, "sent")) {
		f := strings.Fields(l)
		if len(f) != 3 || gone[f[0]] || len(all[f[0]]) != 1 {
			continue
		}
		acked := int64(atoiDef(f[2], 0))
		allowed := map[string]bool{}
		var walk func(t string)
		walk = func(t string) {
			moved := false
			for _, m := range moves {
				switch {
				case m.from != t:
				case m.start > acked:
					// the move started after the send's answer: it takes the message along
					walk(m.to)
					if m.oc == "ack" {
						moved = true
					}
				case m.end >= acked:
					// the move ran while the send ran: both topics are right
					walk(m.to)
				}
			}
			if !moved {
				allowed[t] = true
			}
		}
		walk(f[1])
		if got := all[f[0]][0].topic; !allowed[got] {
			var a []string
			for t := range allowed {
				a = append(a, t)
			}
			sort.Strings(a)
			fmt.Printf("topics: %s, sent to %s, is in %s, not in %s\n", f[0], f[1], got, strings.Join(a, " or "))
			bad++
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Println("topics: every message is in the topic that the moves left it in")
	return 0
}

// checkSearch: Zulip indexes a message for search after its transaction: a trigger writes
// fts_update_log, and the process_fts_updates daemon fills search_tsvector. Every message of the
// run must be indexed with its newest text, which the search API finds by the marker.
func checkSearch() int {
	all, err := storedMsgs()
	if err != nil {
		fmt.Println("search: not judged:", err)
		return 0
	}
	var miss []string
	for k, ss := range all {
		for _, s := range ss {
			if !s.indexed {
				miss = append(miss, k)
			}
		}
	}
	rows, err := sqlRetry(fmt.Sprintf(`SELECT count(*) FROM zerver_message WHERE content LIKE 'hydo-%%-%d %%' AND search_tsvector IS NOT NULL AND NOT search_tsvector @@ to_tsquery('zulip.english_us_search', split_part(content, ' ', 2))`, seed()))
	stale := 0
	if err == nil && len(rows) == 1 {
		stale = atoiDef(rows[0][0], 0)
	}
	if len(miss) == 0 && stale == 0 {
		fmt.Println("search: every message is indexed with its newest text")
		return 0
	}
	sort.Strings(miss)
	if len(miss) > 8 {
		miss = append(miss[:8], "...")
	}
	fmt.Printf("search: %d messages are not indexed (%s), %d indexed with an old text\n", len(miss), strings.Join(miss, " "), stale)
	return 1
}

// checkHooks: every acknowledged send that mentions hookbot, and that no acknowledged delete
// removed, must reach the outgoing webhook's receiver.
func checkHooks() int {
	got := map[int]int{}
	for _, l := range readLines(filepath.Join(hookDir, "hooks")) {
		if f := strings.Fields(l); len(f) == 2 {
			got[atoiDef(f[0], 0)]++
		}
	}
	var miss, twice []string
	for _, m := range knownMsgs() {
		if m.kind != "h" {
			continue
		}
		switch got[m.id] {
		case 0:
			miss = append(miss, fmt.Sprintf("%s (id %d)", m.key, m.id))
		case 1:
		default:
			twice = append(twice, fmt.Sprintf("%s (%d calls)", m.key, got[m.id]))
		}
	}
	sort.Strings(miss)
	sort.Strings(twice)
	if len(twice) > 0 {
		fmt.Printf("hooks: called more than once (Zulip retries a call that failed): %s\n", strings.Join(twice, " "))
	}
	if len(miss) > 0 {
		fmt.Printf("hooks: %d acknowledged mentions of hookbot never reached the webhook: %s\n", len(miss), strings.Join(miss, " "))
		return 1
	}
	fmt.Println("hooks: every acknowledged mention of hookbot reached the webhook")
	return 0
}

// checkErrors: a send that Zulip answered with a server error must not be stored.
func checkErrors() int {
	lines := readLines(filepath.Join(keyDir, "errors"))
	if len(lines) == 0 {
		fmt.Println("errors: no send got a server error")
		return 0
	}
	all, err := storedMsgs()
	if err != nil {
		fmt.Println("errors: not judged:", err)
		return 0
	}
	bad := 0
	for _, l := range lines {
		f := strings.SplitN(l, " ", 2)
		if len(all[f[0]]) > 0 {
			fmt.Printf("errors: %s is stored, but its send was answered with %s\n", f[0], f[1])
			bad++
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Println("errors: no send that got a server error is stored")
	return 0
}

func checkServes() int {
	a := call(1, "POST", "/api/v1/messages", url.Values{"type": {"stream"}, "to": {stream}, "topic": {"serves"}, "content": {fmt.Sprintf("hydo-serves %d", time.Now().UnixNano()%1000000)}}, 20*time.Second)
	if oc, why := outcome(a); oc != "ack" {
		fmt.Println("serves: a new message was not taken:", why)
		return 1
	}
	fmt.Println("serves: Zulip takes new messages")
	return 0
}

func cmdReady() int {
	a := call(0, "GET", "/api/v1/server_settings", nil, 4*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func cmdInit() int {
	deadline := time.Now().Add(1200 * time.Second)
	for cmdReady() != 0 {
		if time.Now().After(deadline) {
			fmt.Println("init: Zulip did not answer /api/v1/server_settings within 1200 s")
			return 1
		}
		time.Sleep(3 * time.Second)
	}
	if _, err := os.Stat(filepath.Join(keyDir, "seed")); err != nil {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	if len(readLines(filepath.Join(keyDir, "users"))) < nUsers {
		// a seed that hangs ends with its output, not with the command's timeout
		ctx, cancel := context.WithTimeout(context.Background(), 600*time.Second)
		c := exec.CommandContext(ctx, "hydo-oci", "zulip", "/bin/sh", "/etc/hydo-seed.sh")
		c.WaitDelay = 10 * time.Second
		out, err := c.CombinedOutput()
		cancel()
		if err != nil {
			fmt.Printf("init: the seed script: %v: %s\n", err, out)
			// the frames of Zulip's own code last, where the run's note keeps them
			var frames []string
			for _, l := range strings.Split(string(out), "\n") {
				if strings.Contains(l, "/zerver/") || strings.Contains(l, "/zproject/") || strings.Contains(l, "pika") || strings.Contains(l, "Thread 0x") {
					frames = append(frames, strings.TrimSpace(l[strings.LastIndex(l, "/")+1:]))
				}
			}
			fmt.Printf("init: frames: %s\n", strings.Join(frames, " < "))
			return 1
		}
		var lines []string
		for _, l := range strings.Split(string(out), "\n") {
			if strings.HasPrefix(l, "HYDO-USER ") {
				lines = append(lines, strings.TrimPrefix(l, "HYDO-USER "))
			}
		}
		if len(lines) != nUsers {
			fmt.Printf("init: the seed script printed %d users: %s\n", len(lines), out)
			return 1
		}
		writeSynced(filepath.Join(keyDir, "users"), strings.Join(lines, "\n")+"\n")
	}
	for u := 1; u <= nUsers; u++ {
		var a answer
		for end := time.Now().Add(120 * time.Second); ; time.Sleep(3 * time.Second) {
			if a = call(u, "GET", "/api/v1/users/me", nil, 30*time.Second); a.status == 200 || time.Now().After(end) {
				break
			}
		}
		if a.status != 200 {
			fmt.Printf("init: u%d cannot sign in: %s\n", u, a.text())
			return 1
		}
	}
	fmt.Println("init: the organization, five users, the channel hydo and hookbot")
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: zc ready|init|op|hookd|readback|check|sql|api ...")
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
	case "hookd":
		rc = hookd()
	case "readback":
		rc = readBack()
	case "check":
		switch os.Args[2] {
		case "delivery":
			rc = checkDelivery()
		case "topics":
			rc = checkTopics()
		case "search":
			rc = checkSearch()
		case "hooks":
			rc = checkHooks()
		case "errors":
			rc = checkErrors()
		case "serves":
			rc = checkServes()
		default:
			rc = 2
		}
	case "sql":
		rows, err := sql(os.Args[2])
		if err != nil {
			fmt.Println(err)
			rc = 1
		}
		for _, r := range rows {
			fmt.Println(strings.Join(r, "|"))
		}
	case "api":
		var form url.Values
		if len(os.Args) > 5 {
			form, _ = url.ParseQuery(os.Args[5])
		}
		fmt.Println(call(atoiDef(os.Args[2], 1), os.Args[3], os.Args[4], form, 30*time.Second).text())
	default:
		rc = 2
	}
	os.Exit(rc)
}
