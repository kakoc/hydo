// kkc is the test client of the Karakeep example: the workload's saves, edits and deletes of
// bookmarks through Karakeep's REST API, the read-back and the checks.
//
//	kkc ready               Karakeep answers GET /api/health
//	kkc init                the user hydo@example.test (the sign-up of the web app) and its API
//	                        key (the exchange that the browser extension and the apps use)
//	kkc op save             one text bookmark: a save, one or two edits of its note, and in one
//	                        command of four a delete (the composer's HYDO_* variables)
//	kkc readback            the final: of the messages check: each write's effect, read back
//	kkc check search        every bookmark that Karakeep holds is found by its search with the
//	                        words of its current note, and no search finds an older note
//	kkc check serves        Karakeep saves a new bookmark and shows it
//
// Karakeep (the service web) listens on 10.89.0.11:3000; it runs its workers in the same
// process. A save commits the bookmark to SQLite and then queues jobs in its queue (a second
// SQLite file): the search worker sends the bookmark to Meilisearch. A search asks Meilisearch
// for the ids and reads the bookmarks from SQLite.
//
// Keys and values. A bookmark is the key c<n> (n is the command that saved it); its title is
// "hydo-<key>-<seed>" and its note "v<k> <word>": k is the seq of the write that set it, and the
// word is a hash of key, seed and k that no other note shares (Meilisearch forgives typos, so
// the words of two notes differ in most letters). The history w (a messages check) has one id
// per write, <letter>.<key>.<seq>.<value>:
//
//	save    p  POST /api/v1/bookmarks (value v<seq>)
//	edit    e  PATCH /api/v1/bookmarks/<id> (value v<seq>)
//	delete  x  DELETE /api/v1/bookmarks/<id> (value x)
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes. A save is never sent again: Karakeep chooses the bookmark's id, so a
// second try would make a second bookmark.
package main

import (
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"
)

const (
	base        = "http://10.89.0.11:3000"
	origin      = "http://10.89.0.11:3000" // NEXTAUTH_URL: the sign-up's CSRF check wants it
	stateDir    = "/tmp/kkc"
	keyDir      = "/data/kkc"
	email       = "hydo@example.test"
	password    = "hydo-karakeep-password"
	opKinds     = "pex"
	eventPrefix = "kk"
)

const (
	meili    = "http://10.89.0.13:7700"
	meiliKey = "hydo0meili0master0key0abcdefghijklmnop" // MEILI_MASTER_KEY of hydo.yaml
)

// indexedNote gives the note of a bookmark's document in Meilisearch's index (the index
// bookmarks that Karakeep writes), to say what the search reads.
func indexedNote(id string) string {
	req, err := http.NewRequest("GET", meili+"/indexes/bookmarks/documents/"+id, nil)
	if err != nil {
		return "?"
	}
	req.Header.Set("Authorization", "Bearer "+meiliKey)
	resp, err := (&http.Client{Timeout: 10 * time.Second}).Do(req)
	if err != nil {
		return "? " + err.Error()
	}
	defer resp.Body.Close()
	if resp.StatusCode == 404 {
		return "(no document)"
	}
	var m map[string]any
	json.NewDecoder(resp.Body).Decode(&m)
	if n, ok := m["note"].(string); ok {
		return fmt.Sprintf("%q", n)
	}
	return fmt.Sprintf("(status %d, no note)", resp.StatusCode)
}

// editPause is the pause before each edit: KKC_EDIT_PAUSE_MS when set (hydo.yaml env:), else
// 200 to 999 ms.
func editPause(r interface{ IntN(int) int }) {
	if ms := atoiDef(os.Getenv("KKC_EDIT_PAUSE_MS"), -1); ms >= 0 {
		time.Sleep(time.Duration(ms) * time.Millisecond)
		return
	}
	pause(r)
}

func title(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

func word(key string, ver string) string {
	h := sha256.Sum256([]byte(fmt.Sprintf("%s/%d/%s", key, seed(), ver)))
	return "hn" + hex.EncodeToString(h[:8])
}

func note(key, ver string) string { return ver + " " + word(key, ver) }

func apiKey() string { return readFirst(filepath.Join(keyDir, "apikey")) }

func call(method, path string, body any, timeout time.Duration) answer {
	h := map[string]string{"Authorization": "Bearer " + apiKey()}
	var b []byte
	if body != nil {
		b = jsonBody(body)
		h["Content-Type"] = "application/json"
	}
	return do(method, path, h, b, timeout)
}

// ---- the commands ----

func ready() int {
	a := do("GET", "/api/health", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	a := do("POST", "/api/auth/sign-up/email", map[string]string{"Content-Type": "application/json", "Origin": origin},
		jsonBody(map[string]string{"name": "hydo", "email": email, "password": password}), 60*time.Second)
	if a.err != nil || (a.status != 200 && !strings.Contains(a.text(), "already")) {
		fmt.Println("kkc: init: sign-up:", a.err, a.text())
		return 1
	}
	x := do("POST", "/api/trpc/apiKeys.exchange", map[string]string{"Content-Type": "application/json"},
		jsonBody(map[string]any{"json": map[string]string{"keyName": "hydo", "email": email, "password": password}}), 60*time.Second)
	res, _ := x.obj()["result"].(map[string]any)
	data, _ := res["data"].(map[string]any)
	js, _ := data["json"].(map[string]any)
	key := str(js, "key")
	if x.err != nil || x.status != 200 || key == "" {
		fmt.Println("kkc: init: API key:", x.err, x.text())
		return 1
	}
	writeSynced(filepath.Join(keyDir, "apikey"), key+"\n")
	fmt.Println("kkc: init: user and API key")
	return 0
}

func pause(r interface{ IntN(int) int }) {
	time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
}

// opSave: one bookmark. The save, then one or two edits of its note, and in one command of four
// a delete. A write whose outcome is not certain ends the command.
func opSave() int {
	r := rng()
	key := "c" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/api/v1/bookmarks", map[string]any{
		"type": "text", "title": title(key), "note": note(key, "v1"),
		"text": "a bookmark of hydo's test, key " + key,
	}, 30*time.Second)
	oc, why := outcome(a)
	id := str(a.obj(), "id")
	if oc == "ack" && id == "" {
		oc, why = "unknown", "no id in the answer: "+a.text()
	}
	finish(o, oc, id, why)
	if oc != "ack" {
		return 0
	}
	for i, n := 0, 1+r.IntN(2); i < n; i++ {
		editPause(r)
		seq++
		v := "v" + strconv.Itoa(seq)
		o := op{"e", key, seq, v}
		begin(o)
		a := call("PATCH", "/api/v1/bookmarks/"+id, map[string]any{"note": note(key, v)}, 30*time.Second)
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
		a := call("DELETE", "/api/v1/bookmarks/"+id, nil, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, id, why)
	}
	return 0
}

// ---- the read-back ----

type bookmark struct {
	id, key, ver, note string
}

func waitServing(until time.Time) bool {
	for {
		a := call("GET", "/api/v1/bookmarks?limit=1", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// allBookmarks lists every bookmark of this seed (GET /api/v1/bookmarks, page by page), by key.
func allBookmarks() (map[string][]bookmark, error) {
	out := map[string][]bookmark{}
	suffix := fmt.Sprintf("-%d", seed())
	cursor := ""
	for page := 0; page < 100; page++ {
		p := "/api/v1/bookmarks?limit=100"
		if cursor != "" {
			p += "&cursor=" + url.QueryEscape(cursor)
		}
		a := call("GET", p, nil, 60*time.Second)
		if a.err != nil || a.status != 200 {
			return nil, fmt.Errorf("GET /api/v1/bookmarks: %v %s", a.err, a.text())
		}
		o := a.obj()
		bs, _ := o["bookmarks"].([]any)
		for _, x := range bs {
			m, _ := x.(map[string]any)
			t := str(m, "title")
			if !strings.HasPrefix(t, "hydo-") || !strings.HasSuffix(t, suffix) {
				continue
			}
			k := strings.TrimSuffix(strings.TrimPrefix(t, "hydo-"), suffix)
			n := str(m, "note")
			out[k] = append(out[k], bookmark{str(m, "id"), k, strings.Fields(n + " ?")[0], n})
		}
		cursor = str(o, "nextCursor")
		if cursor == "" {
			break
		}
	}
	return out, nil
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Karakeep did not answer within 300 s of the heal")
		return 0
	}
	all, err := allBookmarks()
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
	for _, k := range keys {
		bs := all[k]
		got := "x"
		switch {
		case len(bs) == 1:
			got = bs[0].ver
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

// search gives the ids of the bookmarks that a full-text search for q finds.
func search(q string) (map[string]bool, error) {
	a := call("GET", "/api/v1/bookmarks/search?searchMode=fts&limit=20&q="+url.QueryEscape(q), nil, 30*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, fmt.Errorf("search %s: %v %s", q, a.err, a.text())
	}
	out := map[string]bool{}
	bs, _ := a.obj()["bookmarks"].([]any)
	for _, x := range bs {
		m, _ := x.(map[string]any)
		out[str(m, "id")] = true
	}
	return out, nil
}

// checkSearch: every bookmark of the run that Karakeep holds is found by a search for the word
// of its current note, and a search for the word of an older note of the same bookmark does not
// find it. Karakeep's search reads Meilisearch's index; a bookmark that never reached the index,
// or whose last change did not, is not found by its current words.
func checkSearch() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("kkc: check search: Karakeep did not answer within 300 s of the heal")
		return 1
	}
	all, err := allBookmarks()
	if err != nil {
		fmt.Println("kkc: check search:", err)
		return 1
	}
	var keys []string
	for k := range all {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	bad, n, stale := 0, 0, 0
	for _, k := range keys {
		for _, b := range all[k] {
			n++
			if !strings.HasPrefix(b.ver, "v") {
				continue
			}
			found, err := search(word(k, b.ver))
			if err != nil {
				fmt.Println("kkc: check search:", err)
				return 1
			}
			if !found[b.id] {
				bad++
				stale++
				if bad <= 12 {
					fmt.Printf("kkc: check search: %s (%s, note %q) is not found by its note's word %s; the index holds the note %s\n", k, b.id, b.note, word(k, b.ver), indexedNote(b.id))
				}
			}
			cur := atoiDef(strings.TrimPrefix(b.ver, "v"), 0)
			for v := 1; v < cur; v++ {
				old, err := search(word(k, "v"+strconv.Itoa(v)))
				if err == nil && old[b.id] {
					bad++
					if bad <= 12 {
						fmt.Printf("kkc: check search: %s (%s, note %q) is found by the word of its older note v%d\n", k, b.id, b.note, v)
					}
				}
			}
		}
	}
	if bad > 0 {
		fmt.Printf("kkc: check search: %d of %d bookmarks are not found by their current note (%d problems in all)\n", stale, n, bad)
		return 1
	}
	fmt.Printf("kkc: check search: %d bookmarks, each found by its current note\n", n)
	return 0
}

func checkServes() int {
	k := fmt.Sprintf("s%d", time.Now().UnixNano()%1000000)
	a := call("POST", "/api/v1/bookmarks", map[string]any{"type": "text", "title": "serves-" + k, "text": "serves " + k}, 20*time.Second)
	id := str(a.obj(), "id")
	if a.err != nil || a.status/100 != 2 || id == "" {
		fmt.Println("kkc: check serves: save:", a.err, a.text())
		return 1
	}
	g := call("GET", "/api/v1/bookmarks/"+id, nil, 20*time.Second)
	if g.err != nil || g.status != 200 {
		fmt.Println("kkc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/v1/bookmarks/"+id, nil, 20*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: kkc ready|init|op save|readback|check search|check serves")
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
		if arg(2) == "save" {
			rc = opSave()
		}
	case "readback":
		rc = readBack()
	case "check":
		switch arg(2) {
		case "search":
			rc = checkSearch()
		case "serves":
			rc = checkServes()
		}
	}
	os.Exit(rc)
}
