// ldc is the test client of the Linkding example: the workload's saves, edits and deletes of
// bookmarks and their tags through Linkding's REST API, the read-back and the checks.
//
//	ldc ready               Linkding answers GET /health
//	ldc init                an API token of the superuser hydo (made with Django's shell in the
//	                        service, as the settings page makes one)
//	ldc op save             one bookmark with a tag that other commands use too: a save, one or
//	                        two edits of its notes, and in one command of four a delete (the
//	                        composer's HYDO_* variables)
//	ldc op same             a save of a page that other commands save too (one of three URLs)
//	ldc op pair             two saves at the same moment with one new tag, and two saves at the
//	                        same moment of one new page
//	ldc readback            the final: of the messages check: each write's effect, read back
//	ldc check tags          each tag name is one tag, and every bookmark has the tags it was
//	                        saved with
//	ldc check unique        each URL is at most one bookmark: a save of a URL that Linkding
//	                        holds updates that bookmark
//	ldc check serves        Linkding saves a new bookmark and shows it
//
// Linkding listens on 10.89.0.11:9090 (uWSGI, 2 processes of 2 threads). A save looks for a
// bookmark of the same URL and updates it, or makes a new one; its tags are looked up by name
// and made when missing (bookmarks/services/bookmarks.py, bookmarks/services/tags.py).
//
// Keys and values. A bookmark is the key c<n> (n is the command that saved it); its URL is
// "https://example.test/<seed>/<key>" and its notes "v<k>": k is the seq of the write that set
// it. Its tags are "hydo-t<j>-<seed>" (j from 0 to 2, shared by all commands) and "hydo-<key>".
// The history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	save    p  POST /api/bookmarks/ (value v<seq>)
//	edit    e  PATCH /api/bookmarks/<id>/ (value v<seq>)
//	delete  x  DELETE /api/bookmarks/<id>/ (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes.
package main

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"
)

const (
	base        = "http://10.89.0.11:9090"
	stateDir    = "/tmp/ldc"
	keyDir      = "/data/ldc"
	opKinds     = "pex"
	eventPrefix = "ld"
	sharedTags  = 3
	sharedURLs  = 3
)

func pageURL(key string) string { return fmt.Sprintf("https://example.test/%d/%s", seed(), key) }

func sharedTag(j int) string { return fmt.Sprintf("hydo-t%d-%d", j, seed()) }

func sharedURL(j int) string { return fmt.Sprintf("https://example.test/%d/shared%d", seed(), j) }

func token() string { return readFirst(filepath.Join(keyDir, "token")) }

func call(method, path string, body any, timeout time.Duration) answer {
	h := map[string]string{"Authorization": "Token " + token()}
	var b []byte
	if body != nil {
		b = jsonBody(body)
		h["Content-Type"] = "application/json"
	}
	return do(method, path, h, b, timeout)
}

// ---- the commands ----

func ready() int {
	a := do("GET", "/health", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

const tokenPy = `from django.contrib.auth.models import User
from bookmarks.models import ApiToken
u = User.objects.get(username="hydo")
t = ApiToken.objects.create(user=u, name="hydo")
print("TOKEN", t.key)`

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	var out []byte
	var err error
	for try := 0; try < 3; try++ {
		cmd := exec.Command("hydo-oci", "linkding", "python", "manage.py", "shell", "-c", tokenPy)
		out, err = cmd.CombinedOutput()
		if err == nil {
			break
		}
		time.Sleep(5 * time.Second)
	}
	key := ""
	for _, l := range strings.Split(string(out), "\n") {
		if f := strings.Fields(l); len(f) == 2 && f[0] == "TOKEN" {
			key = f[1]
		}
	}
	if key == "" {
		fmt.Printf("ldc: init: no token: %v %.500s\n", err, out)
		return 1
	}
	writeSynced(filepath.Join(keyDir, "token"), key+"\n")
	a := call("GET", "/api/bookmarks/?limit=1", nil, 30*time.Second)
	if a.err != nil || a.status != 200 {
		fmt.Println("ldc: init: the token does not work:", a.err, a.text())
		return 1
	}
	fmt.Println("ldc: init: token made")
	return 0
}

func pause(r interface{ IntN(int) int }) {
	time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
}

// opSave: one bookmark with a shared tag and a tag of its own. The save, one or two edits of its
// notes, and in one command of four a delete. A write whose outcome is not certain ends the
// command. The tags it was saved with are in the synced journal /data/ldc/tags.
func opSave() int {
	r := rng()
	key := "c" + strconv.Itoa(cmdID())
	tags := []string{sharedTag(r.IntN(sharedTags)), "hydo-" + key}
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	appendSynced(filepath.Join(keyDir, "tags"), key+" "+strings.Join(tags, " "))
	a := call("POST", "/api/bookmarks/", map[string]any{
		"url": pageURL(key), "title": "hydo " + key, "notes": "v1", "tag_names": tags,
	}, 30*time.Second)
	oc, why := outcome(a)
	id := ""
	if v, ok := a.obj()["id"].(float64); ok {
		id = strconv.Itoa(int(v))
	}
	if oc == "ack" && id == "" {
		oc, why = "unknown", "no id in the answer: "+a.text()
	}
	finish(o, oc, id, why)
	if oc != "ack" {
		return 0
	}
	for i, n := 0, 1+r.IntN(2); i < n; i++ {
		pause(r)
		seq++
		v := "v" + strconv.Itoa(seq)
		o := op{"e", key, seq, v}
		begin(o)
		a := call("PATCH", "/api/bookmarks/"+id+"/", map[string]any{"notes": v}, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		pause(r)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", "/api/bookmarks/"+id+"/", nil, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
	}
	return 0
}

// opSame: a save of one of three pages that other commands save too, as two devices or a
// browser extension and the web page save the same page.
func opSame() int {
	r := rng()
	j := r.IntN(sharedURLs)
	a := call("POST", "/api/bookmarks/", map[string]any{
		"url": sharedURL(j), "title": fmt.Sprintf("shared %d", j), "notes": "from " + strconv.Itoa(cmdID()),
	}, 30*time.Second)
	oc, why := outcome(a)
	hrec("same", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "save", strconv.Itoa(j))
	if oc != "ack" {
		fmt.Fprintf(os.Stderr, "ldc: same %d: %s: %s\n", j, oc, why)
	}
	return 0
}

// opPair: two saves at the same moment that share a tag name that does not exist yet, and two
// saves at the same moment of one new page, as two devices or the browser extension and the web
// page do.
func opPair() int {
	tag := fmt.Sprintf("hydo-p%d-%d", cmdID(), seed())
	page := fmt.Sprintf("https://example.test/%d/pair%d", seed(), cmdID())
	bodies := []map[string]any{
		{"url": fmt.Sprintf("https://example.test/%d/pair%d-a", seed(), cmdID()), "title": "pair a", "tag_names": []string{tag}},
		{"url": fmt.Sprintf("https://example.test/%d/pair%d-b", seed(), cmdID()), "title": "pair b", "tag_names": []string{tag}},
		{"url": page, "title": "pair same 1"},
		{"url": page, "title": "pair same 2"},
	}
	done := make(chan struct{}, len(bodies))
	for i, b := range bodies {
		go func(i int, b map[string]any) {
			defer func() { done <- struct{}{} }()
			a := call("POST", "/api/bookmarks/", b, 30*time.Second)
			oc, why := outcome(a)
			hrec("same", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "pair", strconv.Itoa(i))
			if oc != "ack" {
				fmt.Fprintf(os.Stderr, "ldc: pair %d: %s: %s\n", i, oc, why)
			}
		}(i, b)
	}
	for range bodies {
		<-done
	}
	return 0
}

// ---- the read-back ----

type bookmark struct {
	id   string
	url  string
	note string
	tags []string
}

func waitServing(until time.Time) bool {
	for {
		a := call("GET", "/api/bookmarks/?limit=1", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// allBookmarks lists every bookmark of this seed (GET /api/bookmarks/, page by page).
func allBookmarks() ([]bookmark, error) {
	var out []bookmark
	prefix := fmt.Sprintf("https://example.test/%d/", seed())
	next := "/api/bookmarks/?limit=100"
	for page := 0; page < 100 && next != ""; page++ {
		a := call("GET", next, nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, fmt.Errorf("GET %s: %v %s", next, a.err, a.text())
		}
		o := a.obj()
		rs, _ := o["results"].([]any)
		for _, x := range rs {
			m, _ := x.(map[string]any)
			u := str(m, "url")
			if !strings.HasPrefix(u, prefix) {
				continue
			}
			b := bookmark{url: u, note: str(m, "notes")}
			if v, ok := m["id"].(float64); ok {
				b.id = strconv.Itoa(int(v))
			}
			ts, _ := m["tag_names"].([]any)
			for _, t := range ts {
				if s, ok := t.(string); ok {
					b.tags = append(b.tags, s)
				}
			}
			out = append(out, b)
		}
		next = str(o, "next")
		if i := strings.Index(next, "/api/"); i >= 0 {
			next = next[i:]
		}
	}
	return out, nil
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Linkding did not answer within 300 s of the heal")
		return 0
	}
	all, err := allBookmarks()
	if err != nil {
		fmt.Println("no read-back:", err)
		return 0
	}
	byURL := map[string][]bookmark{}
	for _, b := range all {
		byURL[b.url] = append(byURL[b.url], b)
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	for _, k := range keys {
		bs := byURL[pageURL(k)]
		got := "x"
		switch {
		case len(bs) == 1:
			got = bs[0].note
		case len(bs) > 1:
			got = fmt.Sprintf("dup%d", len(bs))
		}
		i, it, bad := judgeKey(k, by[k], oc, got, len(bs))
		ids, items = append(ids, i...), append(items, it...)
		if bad != "" {
			if odd++; odd <= 12 {
				fmt.Println(bad)
			}
		}
	}
	emitReadback(ids, items)
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
	return 0
}

// ---- the checks ----

// checkTags: each tag name of the run is one tag (Linkding treats names without case and has no
// unique constraint; a duplicate makes every later lookup of the name log an error and use the
// first), and every bookmark that Linkding holds has the tags it was saved with.
func checkTags() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("ldc: check tags: Linkding did not answer within 300 s of the heal")
		return 1
	}
	count := map[string]int{}
	next := "/api/tags/?limit=1000"
	for page := 0; page < 100 && next != ""; page++ {
		a := call("GET", next, nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			fmt.Println("ldc: check tags:", a.err, a.text())
			return 1
		}
		o := a.obj()
		rs, _ := o["results"].([]any)
		for _, x := range rs {
			m, _ := x.(map[string]any)
			n := strings.ToLower(str(m, "name"))
			if strings.HasPrefix(n, "hydo-") {
				count[n]++
			}
		}
		next = str(o, "next")
		if i := strings.Index(next, "/api/"); i >= 0 {
			next = next[i:]
		}
	}
	bad := 0
	var names []string
	for n := range count {
		names = append(names, n)
	}
	sort.Strings(names)
	for _, n := range names {
		if count[n] > 1 {
			bad++
			fmt.Printf("ldc: check tags: the tag %s exists %d times\n", n, count[n])
		}
	}
	saved := map[string][]string{}
	for _, l := range readLines(filepath.Join(keyDir, "tags")) {
		f := strings.Fields(l)
		if len(f) > 1 {
			saved[f[0]] = f[1:]
		}
	}
	all, err := allBookmarks()
	if err != nil {
		fmt.Println("ldc: check tags:", err)
		return 1
	}
	for _, b := range all {
		k := b.url[strings.LastIndex(b.url, "/")+1:]
		want, ok := saved[k]
		if !ok {
			continue
		}
		have := map[string]bool{}
		for _, t := range b.tags {
			have[strings.ToLower(t)] = true
		}
		for _, t := range want {
			if !have[strings.ToLower(t)] {
				bad++
				fmt.Printf("ldc: check tags: %s lacks its tag %s (it has %v)\n", k, t, b.tags)
			}
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("ldc: check tags: %d tags, each once; every bookmark has its tags\n", len(count))
	return 0
}

// checkUnique: each URL of the run is at most one bookmark.
func checkUnique() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("ldc: check unique: Linkding did not answer within 300 s of the heal")
		return 1
	}
	all, err := allBookmarks()
	if err != nil {
		fmt.Println("ldc: check unique:", err)
		return 1
	}
	n := map[string]int{}
	for _, b := range all {
		n[b.url]++
	}
	bad := 0
	var urls []string
	for u := range n {
		urls = append(urls, u)
	}
	sort.Strings(urls)
	for _, u := range urls {
		if c := n[u]; c > 1 {
			bad++
			fmt.Printf("ldc: check unique: %s is %d bookmarks\n", u, c)
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("ldc: check unique: %d URLs, each one bookmark\n", len(urls))
	return 0
}

func checkServes() int {
	k := fmt.Sprintf("serves%d", time.Now().UnixNano()%1000000)
	a := call("POST", "/api/bookmarks/", map[string]any{"url": "https://example.test/serves/" + k, "title": k}, 20*time.Second)
	id := ""
	if v, ok := a.obj()["id"].(float64); ok {
		id = strconv.Itoa(int(v))
	}
	if a.err != nil || a.status/100 != 2 || id == "" {
		fmt.Println("ldc: check serves: save:", a.err, a.text())
		return 1
	}
	g := call("GET", "/api/bookmarks/"+id+"/", nil, 20*time.Second)
	if g.err != nil || g.status != 200 {
		fmt.Println("ldc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/bookmarks/"+id+"/", nil, 20*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: ldc ready|init|op save|op same|op pair|readback|check tags|check unique|check serves")
		os.Exit(2)
	}
	arg := func(i int) string {
		if len(os.Args) > i {
			return os.Args[i]
		}
		return ""
	}
	rc := 2
	switch os.Args[1] {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op":
		switch arg(2) {
		case "save":
			rc = opSave()
		case "same":
			rc = opSame()
		case "pair":
			rc = opPair()
		}
	case "readback":
		rc = readBack()
	case "check":
		switch arg(2) {
		case "tags":
			rc = checkTags()
		case "unique":
			rc = checkUnique()
		case "serves":
			rc = checkServes()
		}
	}
	os.Exit(rc)
}
