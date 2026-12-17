// frc is the test client of the FreshRSS example: the workload's marks of articles as read,
// unread, starred and unstarred through FreshRSS's Google Reader API, the read-back and the checks.
//
//	frc ready               FreshRSS answers GET /api/greader.php
//	frc init                the installation (cli/do-install.php and cli/create-user.php through
//	                        hydo-oci, as `docker exec` does it), the sign-in, and three feeds of the
//	                        fake feed server (fakes: in hydo.yaml), 20 articles each
//	frc op mark             two articles of its own: two to four marks each, one id at a time
//	frc op bulk             one mark of 6 to 9 articles of the third feed at once (FreshRSS's path
//	                        for many ids)
//	frc readback            the final: of the messages check: each mark, read back from the read
//	                        and starred streams
//	frc check counts        every feed's unread count is the number of its unread articles
//	frc check serves        FreshRSS takes a mark and shows it
//
// FreshRSS (nginx and PHP) listens on 10.89.0.11:80. The fake feed server is 10.89.0.1:9001.
//
// Keys and values. The register of an article's read state is r<n>, of its starred state s<n> (n is
// the article's index, 0 to 39: the first two feeds). The values are 1 and 0. The history w (a
// messages check) has one id per mark, <letter>.<key>.<seq>.<value>:
//
//	read     m  edit-tag a= or r= user/-/state/com.google/read
//	starred  m  edit-tag a= or r= user/-/state/com.google/starred
//
// Command n owns the articles 2(n mod 20) and 2(n mod 20)+1, so two commands rarely mark one
// article at once; seq is n*100+k, so a later command's marks sort after an earlier one's.
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): the answer 200 "OK"
// acknowledges; a 4xx fails; every other answer, a timeout and no answer are unknown.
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
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"syscall"
	"time"
)

const (
	base     = "http://10.89.0.11:80"
	stateDir = "/tmp/frc"
	keyDir   = "/data/frc"
	user     = "hydo"
	apiPass  = "hydo-api-password-1"
	nFeeds   = 3
	perFeed  = 20
	feedBase = "http://10.89.0.1:9001/feed/"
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

// seed is the run's seed. init keeps it in /data/frc/seed: the read-back, a final command, may run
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
// (A=fr.mark_sent+<ms>:kill-now-freshrss).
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
// HTTP and the Google Reader API

type answer struct {
	status int
	body   []byte
	err    error
}

func (a answer) text() string {
	if a.err != nil {
		return a.err.Error()
	}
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
	c := &http.Client{Timeout: timeout}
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

const api = "/api/greader.php"

// auth gives the API's sign-in (ClientLogin), kept in /tmp/frc/auth.
func auth() (string, error) {
	p := filepath.Join(stateDir, "auth")
	if l := readLines(p); len(l) > 0 {
		return l[0], nil
	}
	f := url.Values{"Email": {user}, "Passwd": {apiPass}}
	a := do("POST", api+"/accounts/ClientLogin", map[string]string{"Content-Type": "application/x-www-form-urlencoded"}, []byte(f.Encode()), 30*time.Second)
	if a.err != nil || a.status != 200 {
		return "", fmt.Errorf("ClientLogin: %s", a.text())
	}
	for _, l := range strings.Split(string(a.body), "\n") {
		if strings.HasPrefix(l, "Auth=") {
			os.MkdirAll(stateDir, 0o755)
			os.WriteFile(p, []byte(l[5:]+"\n"), 0o644)
			return l[5:], nil
		}
	}
	return "", fmt.Errorf("ClientLogin: no Auth: %s", a.text())
}

func call(method, path string, form url.Values, timeout time.Duration) answer {
	tok, err := auth()
	if err != nil {
		return answer{err: err}
	}
	h := map[string]string{"Authorization": "GoogleLogin auth=" + tok}
	var b []byte
	if form != nil {
		h["Content-Type"] = "application/x-www-form-urlencoded"
		b = []byte(form.Encode())
	}
	a := do(method, api+path, h, b, timeout)
	if a.status == 401 {
		os.Remove(filepath.Join(stateDir, "auth"))
	}
	return a
}

// editToken gives the T token of edit-tag.
func editToken() (string, error) {
	p := filepath.Join(stateDir, "T")
	if l := readLines(p); len(l) > 0 {
		return l[0], nil
	}
	a := call("GET", "/reader/api/0/token", nil, 30*time.Second)
	if a.err != nil || a.status != 200 {
		return "", fmt.Errorf("token: %s", a.text())
	}
	t := strings.TrimSpace(string(a.body))
	os.MkdirAll(stateDir, 0o755)
	os.WriteFile(p, []byte(t+"\n"), 0o644)
	return t, nil
}

const (
	tagRead    = "user/-/state/com.google/read"
	tagStarred = "user/-/state/com.google/starred"
)

// editTag adds (on) or removes the tag of the articles.
func editTag(ids []string, tag string, on bool) answer {
	t, err := editToken()
	if err != nil {
		return answer{err: err}
	}
	f := url.Values{"T": {t}, "i": ids}
	if on {
		f.Set("a", tag)
	} else {
		f.Set("r", tag)
	}
	return call("POST", "/reader/api/0/edit-tag", f, 60*time.Second)
}

func outcome(a answer) (string, string) {
	switch {
	case a.err != nil:
		return "unknown", a.err.Error()
	case a.status == 200 && strings.TrimSpace(string(a.body)) == "OK":
		return "ack", ""
	case a.status >= 400 && a.status < 500 && a.status != 408 && a.status != 429:
		return "failed", a.text()
	}
	return "unknown", a.text()
}

// streamIDs gives the ids of a stream's articles (stream/items/ids).
func streamIDs(stream string, extra url.Values) (map[string]bool, error) {
	q := url.Values{"s": {stream}, "n": {"1000"}, "output": {"json"}}
	for k, v := range extra {
		q[k] = v
	}
	a := call("GET", "/reader/api/0/stream/items/ids?"+q.Encode(), nil, 60*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, fmt.Errorf("ids of %s: %s", stream, a.text())
	}
	var m struct {
		ItemRefs []struct {
			ID string `json:"id"`
		} `json:"itemRefs"`
	}
	if err := json.Unmarshal(a.body, &m); err != nil {
		return nil, fmt.Errorf("ids of %s: %v: %s", stream, err, a.text())
	}
	out := map[string]bool{}
	for _, r := range m.ItemRefs {
		out[r.ID] = true
	}
	return out, nil
}

// articles gives the ids of the articles by index (keyDir/articles: "<index> <feed> <id>").
func articles() ([]string, []int) {
	var ids []string
	var feeds []int
	for _, l := range readLines(filepath.Join(keyDir, "articles")) {
		f := strings.Fields(l)
		if len(f) == 3 {
			ids = append(ids, f[2])
			feeds = append(feeds, atoiDef(f[1], 0))
		}
	}
	return ids, feeds
}

func feedIDs() []string { return readLines(filepath.Join(keyDir, "feeds")) }

// ---------------------------------------------------------------------------------------------
// Commands

func ready() int {
	a := do("GET", api, nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

// inService runs a command in the FreshRSS service's root as its user abc, as `docker exec
// --user abc freshrss ...` does.
func inService(args ...string) (string, error) {
	full := append([]string{"freshrss", "/.hydo/busybox", "chpst", "-u", "abc"}, args...)
	out, err := exec.Command("hydo-oci", full...).CombinedOutput()
	return string(out), err
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	if ids, _ := articles(); len(ids) == nFeeds*perFeed {
		fmt.Println("frc: init: done before")
		return 0
	}
	if len(readLines(filepath.Join(keyDir, "seed"))) == 0 {
		appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	}
	if len(readLines(filepath.Join(keyDir, "installed"))) == 0 {
		out, err := inService("php", "/app/www/cli/do-install.php", "--default-user", user, "--auth-type", "form",
			"--api-enabled", "--base-url", base, "--db-type", "sqlite", "--environment", "production")
		fmt.Print(out)
		if err != nil && !strings.Contains(out, "already installed") {
			fmt.Println("frc: init: do-install:", err)
			return 1
		}
		out, err = inService("php", "/app/www/cli/create-user.php", "--user", user, "--password", "hydo-password-1",
			"--api-password", apiPass)
		fmt.Print(out)
		if err != nil && !strings.Contains(out, "already exists") {
			fmt.Println("frc: init: create-user:", err)
			return 1
		}
		appendSynced(filepath.Join(keyDir, "installed"), "done")
	}
	if len(feedIDs()) < nFeeds {
		os.Remove(filepath.Join(keyDir, "feeds"))
		for n := 1; n <= nFeeds; n++ {
			a := call("POST", "/reader/api/0/subscription/quickadd", url.Values{"quickadd": {feedBase + strconv.Itoa(n)}}, 120*time.Second)
			var m struct {
				StreamID   string `json:"streamId"`
				NumResults int    `json:"numResults"`
			}
			if a.err != nil || a.status != 200 || json.Unmarshal(a.body, &m) != nil || m.StreamID == "" {
				fmt.Println("frc: init: quickadd", n, a.text())
				return 1
			}
			appendSynced(filepath.Join(keyDir, "feeds"), m.StreamID)
		}
	}
	os.Remove(filepath.Join(keyDir, "articles"))
	idx := 0
	for fi, fid := range feedIDs() {
		q := url.Values{"s": {fid}, "n": {"1000"}, "output": {"json"}, "r": {"o"}}
		a := call("GET", "/reader/api/0/stream/items/ids?"+q.Encode(), nil, 60*time.Second)
		var m struct {
			ItemRefs []struct {
				ID string `json:"id"`
			} `json:"itemRefs"`
		}
		if a.err != nil || a.status != 200 || json.Unmarshal(a.body, &m) != nil || len(m.ItemRefs) != perFeed {
			fmt.Println("frc: init: articles of", fid, a.text())
			return 1
		}
		for _, r := range m.ItemRefs {
			appendSynced(filepath.Join(keyDir, "articles"), fmt.Sprintf("%d %d %s", idx, fi, r.ID))
			idx++
		}
	}
	fmt.Println("frc: init: feeds", feedIDs(), "articles", idx)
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
	if len(p) != 4 || p[0] != "m" {
		return op{}, false
	}
	return op{p[0], p[1], atoiDef(p[2], 0), p[3]}, true
}

func finish(o op, oc, why string) {
	appendSynced(filepath.Join(keyDir, "outcomes"), o.id()+" "+oc)
	appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" "+oc)
	if oc == "ack" {
		appendLine(os.Getenv("HYDO_ACKED"), o.id())
	}
	t := map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc]
	hrec("w", cmdID(), t, "send", "w", o.id())
	if oc == "ack" {
		event("fr.mark_acked")
	} else {
		fmt.Fprintf(os.Stderr, "frc: %s: %s: %s\n", o.id(), oc, why)
	}
}

func opMark() int {
	r := rng()
	ids, _ := articles()
	if len(ids) < 2*perFeed {
		fmt.Fprintln(os.Stderr, "frc: op mark: no articles")
		return 0
	}
	base := 2 * (cmdID() % perFeed)
	k := 0
	for _, n := range []int{base, base + 1} {
		marks := 2 + r.IntN(3)
		for i := 0; i < marks; i++ {
			time.Sleep(time.Duration(100+r.IntN(600)) * time.Millisecond)
			kind, tag := "r", tagRead
			if r.IntN(3) == 0 {
				kind, tag = "s", tagStarred
			}
			on := r.IntN(2) == 0
			v := map[bool]string{true: "1", false: "0"}[on]
			k++
			o := op{"m", kind + strconv.Itoa(n), cmdID()*100 + k, v}
			appendLine(os.Getenv("HYDO_OUTCOMES"), o.id()+" unknown")
			hrec("w", cmdID(), "invoke", "send", "w", o.id())
			event("fr.mark_sent")
			oc, why := outcome(editTag([]string{ids[n]}, tag, on))
			finish(o, oc, why)
			if oc != "ack" {
				return 0
			}
		}
	}
	return 0
}

func opBulk() int {
	r := rng()
	ids, feeds := articles()
	var third []string
	for i, id := range ids {
		if feeds[i] == nFeeds-1 {
			third = append(third, id)
		}
	}
	if len(third) == 0 {
		return 0
	}
	r.Shuffle(len(third), func(i, j int) { third[i], third[j] = third[j], third[i] })
	pick := third[:6+r.IntN(4)]
	on := r.IntN(2) == 0
	event("fr.bulk_sent")
	oc, why := outcome(editTag(pick, tagRead, on))
	if oc != "ack" {
		fmt.Fprintf(os.Stderr, "frc: bulk mark of %d: %s: %s\n", len(pick), oc, why)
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

func waitServing(until time.Time) bool {
	for {
		a := call("GET", "/reader/api/0/user-info?output=json", nil, 15*time.Second)
		if a.err == nil && a.status == 200 {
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
		fmt.Println("no read-back: FreshRSS did not answer within 300 s of the heal")
		return 0
	}
	read, err := streamIDs(tagRead, nil)
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	starred, err := streamIDs(tagStarred, nil)
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	ids, _ := articles()
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var hids, items []string
	odd := 0
	for _, k := range keys {
		n := atoiDef(k[1:], -1)
		if n < 0 || n >= len(ids) {
			continue
		}
		set := read
		if k[0] == 's' {
			set = starred
		}
		v := map[bool]string{true: "1", false: "0"}[set[ids[n]]]
		ops := by[k]
		lastAck := -1
		for i, o := range ops {
			if oc[o.id()] == "ack" {
				lastAck = i
			}
		}
		cand := map[string]bool{}
		if lastAck >= 0 {
			cand[ops[lastAck].val] = true
			for i, o := range ops {
				if i > lastAck && oc[o.id()] == "unknown" {
					cand[o.val] = true
				}
			}
		} else {
			cand["0"], cand["1"] = true, true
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
						it += ";f=0;e=" + enc("the article's state is "+v)
					}
				}
			case oc[o.id()] == "failed":
				it += ";s=fail;e=refused"
			default:
				it += ";s=info"
			}
			hids, items = append(hids, o.id()), append(items, it)
		}
		if !cand[v] {
			if odd++; odd <= 12 {
				fmt.Printf("%s (article %s) is %s, the last acknowledged mark set %s\n", k, ids[n], v, ops[lastAck].val)
			}
		}
	}
	for i := 0; i < len(items); i += 20 {
		j := min(i+20, len(items))
		hrec("w", proc, "invoke", append([]string{"status", "w"}, hids[i:j]...)...)
		hrec("w", proc, "ok", append([]string{"status", "w"}, items[i:j]...)...)
	}
	fmt.Printf("read back %d marks of %d registers\n", len(items), len(keys))
	return 0
}

func checkCounts() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("frc: check counts: FreshRSS did not answer within 300 s of the heal")
		return 1
	}
	a := call("GET", "/reader/api/0/unread-count?output=json", nil, 60*time.Second)
	var m struct {
		UnreadCounts []struct {
			ID    string `json:"id"`
			Count int    `json:"count"`
		} `json:"unreadcounts"`
	}
	if a.err != nil || a.status != 200 || json.Unmarshal(a.body, &m) != nil {
		fmt.Println("frc: check counts: unread-count:", a.text())
		return 1
	}
	shown := map[string]int{}
	for _, u := range m.UnreadCounts {
		shown[u.ID] = u.Count
	}
	bad := 0
	for _, fid := range feedIDs() {
		all, err := streamIDs(fid, nil)
		if err != nil {
			fmt.Println("frc: check counts:", err)
			return 1
		}
		unread, err := streamIDs(fid, url.Values{"xt": {tagRead}})
		if err != nil {
			fmt.Println("frc: check counts:", err)
			return 1
		}
		if len(all) != perFeed {
			bad++
			fmt.Printf("frc: check counts: %s has %d articles, the feed has %d\n", fid, len(all), perFeed)
		}
		if shown[fid] != len(unread) {
			bad++
			fmt.Printf("frc: check counts: %s shows %d unread, and %d of its articles are unread\n", fid, shown[fid], len(unread))
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("frc: check counts: %d feeds, each count right\n", len(feedIDs()))
	return 0
}

func checkServes() int {
	ids, _ := articles()
	if len(ids) == 0 {
		fmt.Println("frc: check serves: no articles")
		return 1
	}
	id := ids[len(ids)-1]
	if oc, why := outcome(editTag([]string{id}, tagStarred, true)); oc != "ack" {
		fmt.Println("frc: check serves: mark:", why)
		return 1
	}
	st, err := streamIDs(tagStarred, nil)
	if err != nil || !st[id] {
		fmt.Println("frc: check serves: the mark is not shown:", err)
		return 1
	}
	editTag([]string{id}, tagStarred, false)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: frc ready|init|op mark|op bulk|readback|check counts|check serves")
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
	case "op mark":
		rc = opMark()
	case "op bulk":
		rc = opBulk()
	case "readback ":
		rc = readBack()
	case "check counts":
		rc = checkCounts()
	case "check serves":
		rc = checkServes()
	}
	os.Exit(rc)
}
