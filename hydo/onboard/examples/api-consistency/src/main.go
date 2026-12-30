// notes: a small notes service for hydo's example of the API consistency check (Milestone 571,
// tentative number; hydo.yaml next to src/).
//
//	notes db  [--dir D]    a durable key-value store on 127.0.0.1:7001: every write is in its
//	                       file (written, synced and renamed) before the answer
//	notes api [--bug B]    the notes API on 127.0.0.1:8080 over the store, with a cache of the
//	                       notes it read:
//	                         POST /notes {"title":...}       -> 201 {"id","title","version"}
//	                         GET /notes/<id>                 -> 200 with an ETag, or 404
//	                         PUT /notes/<id> {"title":...}   -> 200 (If-Match: the version it
//	                                                            replaces, else 412)
//	                         DELETE /notes/<id>              -> 204
//	                         GET /notes                      -> 200 [every note, from the store]
//
// Standard library only. The two planted bugs (--bug):
//
//	stale       the cache keeps a note's last read value and, when the store does not answer
//	            (while it starts again), answers that copy and puts it back into the cache, where
//	            it stays after the store is back: a stale read, a read that goes back in time,
//	            and a deleted note that comes back.
//	lostupdate  an update with If-Match reads the note's version, compares it, and then writes
//	            without a condition, so two updates that read the same version both succeed.
package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"sync"
	"time"
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: notes db [--dir D] | notes api [--bug stale|lostupdate]")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "db":
		fs := flag.NewFlagSet("db", flag.ExitOnError)
		dir := fs.String("dir", "/data/notes", "where the store keeps its file")
		fs.Parse(os.Args[2:])
		runDB(*dir)
	case "api":
		fs := flag.NewFlagSet("api", flag.ExitOnError)
		bug := fs.String("bug", "", "stale | lostupdate | empty for none")
		fs.Parse(os.Args[2:])
		runAPI(*bug)
	default:
		fmt.Fprintln(os.Stderr, "notes: db or api")
		os.Exit(2)
	}
}

// ------------------------------------------------------------------------------- the store

type rec struct {
	Value   string `json:"value"`
	Version int64  `json:"version"`
}

type store struct {
	mu   sync.Mutex
	path string
	Seq  int64          `json:"seq"`
	KV   map[string]rec `json:"kv"`
}

func (s *store) save() error {
	b, err := json.Marshal(s)
	if err != nil {
		return err
	}
	tmp := s.path + ".tmp"
	f, err := os.Create(tmp)
	if err != nil {
		return err
	}
	if _, err := f.Write(b); err != nil {
		f.Close()
		return err
	}
	if err := f.Sync(); err != nil {
		f.Close()
		return err
	}
	f.Close()
	if err := os.Rename(tmp, s.path); err != nil {
		return err
	}
	d, err := os.Open(filepath.Dir(s.path))
	if err == nil {
		d.Sync()
		d.Close()
	}
	return nil
}

func runDB(dir string) {
	os.MkdirAll(dir, 0o755)
	s := &store{path: filepath.Join(dir, "store.json"), KV: map[string]rec{}}
	if b, err := os.ReadFile(s.path); err == nil {
		if err := json.Unmarshal(b, s); err != nil {
			log.Fatalf("store: %v", err)
		}
		if s.KV == nil {
			s.KV = map[string]rec{}
		}
	}
	mux := http.NewServeMux()
	// POST /seq: the next id
	mux.HandleFunc("/seq", func(w http.ResponseWriter, r *http.Request) {
		s.mu.Lock()
		defer s.mu.Unlock()
		s.Seq++
		if err := s.save(); err != nil {
			http.Error(w, err.Error(), 500)
			return
		}
		fmt.Fprintf(w, "%d", s.Seq)
	})
	// GET /kv: every key with its record
	mux.HandleFunc("/kv", func(w http.ResponseWriter, r *http.Request) {
		s.mu.Lock()
		defer s.mu.Unlock()
		json.NewEncoder(w).Encode(s.KV)
	})
	// /kv/<key>: GET, PUT (?if=<version>: only when the record has that version), DELETE
	mux.HandleFunc("/kv/", func(w http.ResponseWriter, r *http.Request) {
		k := strings.TrimPrefix(r.URL.Path, "/kv/")
		s.mu.Lock()
		defer s.mu.Unlock()
		cur, ok := s.KV[k]
		switch r.Method {
		case "GET":
			if !ok {
				http.Error(w, "no such key", 404)
				return
			}
			json.NewEncoder(w).Encode(cur)
		case "PUT":
			b, _ := io.ReadAll(r.Body)
			if r.URL.Query().Get("exists") != "" && !ok {
				http.Error(w, "no such key", 404)
				return
			}
			if want := r.URL.Query().Get("if"); want != "" {
				if !ok || strconv.FormatInt(cur.Version, 10) != want {
					http.Error(w, "version", 412)
					return
				}
			}
			n := rec{Value: string(b), Version: cur.Version + 1}
			s.KV[k] = n
			if err := s.save(); err != nil {
				s.KV[k] = cur
				http.Error(w, err.Error(), 500)
				return
			}
			json.NewEncoder(w).Encode(n)
		case "DELETE":
			if !ok {
				http.Error(w, "no such key", 404)
				return
			}
			delete(s.KV, k)
			if err := s.save(); err != nil {
				s.KV[k] = cur
				http.Error(w, err.Error(), 500)
				return
			}
			w.WriteHeader(204)
		}
	})
	log.Printf("store: %d keys, listening on 127.0.0.1:7001", len(s.KV))
	log.Fatal(http.ListenAndServe("127.0.0.1:7001", mux))
}

// ------------------------------------------------------------------------------- the API

const db = "http://127.0.0.1:7001"

var client = &http.Client{Timeout: 2 * time.Second}

var errNotFound = errors.New("not found")

func call(method, path string, body []byte) ([]byte, int, error) {
	req, _ := http.NewRequest(method, db+path, bytes.NewReader(body))
	resp, err := client.Do(req)
	if err != nil {
		return nil, 0, err
	}
	defer resp.Body.Close()
	b, err := io.ReadAll(resp.Body)
	return b, resp.StatusCode, err
}

func dbGet(id string) (rec, error) {
	b, st, err := call("GET", "/kv/note:"+id, nil)
	if err != nil {
		return rec{}, err
	}
	if st == 404 {
		return rec{}, errNotFound
	}
	if st != 200 {
		return rec{}, fmt.Errorf("store: %d", st)
	}
	var r rec
	return r, json.Unmarshal(b, &r)
}

// dbPut writes a note; ifv > 0 makes it conditional on that version, and update only on a note
// that exists.
func dbPut(id, value string, ifv int64, update bool) (rec, int, error) {
	q := "?"
	if ifv > 0 {
		q += fmt.Sprintf("if=%d&", ifv)
	}
	if update {
		q += "exists=1"
	}
	b, st, err := call("PUT", "/kv/note:"+id+q, []byte(value))
	if err != nil || st != 200 {
		return rec{}, st, err
	}
	var r rec
	return r, st, json.Unmarshal(b, &r)
}

type note struct {
	ID      string `json:"id"`
	Title   string `json:"title"`
	Version int64  `json:"version"`
}

type api struct {
	bug string
	// one lock for the cache: a read from the store and its copy into the cache happen under it,
	// and a write forgets the note's copy under it after the store took the write
	mu    sync.Mutex
	cache map[string]rec
	// stale: the last value read from the store, for when it does not answer
	last map[string]rec
	// the notes that a write without an answer touched: the store may still apply that write
	// later, so their reads always go to the store
	uncached map[string]bool
}

func (a *api) answer(w http.ResponseWriter, st int, id string, r rec) {
	w.Header().Set("Content-Type", "application/json")
	w.Header().Set("ETag", strconv.FormatInt(r.Version, 10))
	w.WriteHeader(st)
	json.NewEncoder(w).Encode(note{ID: id, Title: r.Value, Version: r.Version})
}

func title(r *http.Request) (string, bool) {
	var n struct {
		Title string `json:"title"`
	}
	if err := json.NewDecoder(r.Body).Decode(&n); err != nil || n.Title == "" {
		return "", false
	}
	return n.Title, true
}

// validate stands for the work an app does between reading a record and saving it (loading
// related rows, checking the input): a few milliseconds.
func validate() { time.Sleep(10 * time.Millisecond) }

func (a *api) get(w http.ResponseWriter, id string) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if r, ok := a.cache[id]; ok {
		a.answer(w, 200, id, r)
		return
	}
	r, err := dbGet(id)
	switch {
	case err == nil:
		if !a.uncached[id] {
			a.cache[id] = r
		}
		a.last[id] = r
		a.answer(w, 200, id, r)
	case errors.Is(err, errNotFound):
		http.Error(w, "no such note", 404)
	case a.bug == "stale":
		// the planted bug: serve (and cache) the last copy while the store does not answer
		if r, ok := a.last[id]; ok {
			a.cache[id] = r
			a.answer(w, 200, id, r)
			return
		}
		http.Error(w, "store: "+err.Error(), 503)
	default:
		http.Error(w, "store: "+err.Error(), 503)
	}
}

func (a *api) put(w http.ResponseWriter, r *http.Request, id string) {
	t, ok := title(r)
	if !ok {
		http.Error(w, "a title", 400)
		return
	}
	var ifv int64
	if m := r.Header.Get("If-Match"); m != "" {
		v, err := strconv.ParseInt(strings.Trim(m, `"W/`), 10, 64)
		if err != nil {
			http.Error(w, "If-Match: a version", 400)
			return
		}
		ifv = v
	}
	if a.bug == "lostupdate" && ifv > 0 {
		// the planted bug: check, then write without a condition
		cur, err := dbGet(id)
		if errors.Is(err, errNotFound) {
			http.Error(w, "no such note", 404)
			return
		}
		if err != nil {
			http.Error(w, "store: "+err.Error(), 503)
			return
		}
		if cur.Version != ifv {
			http.Error(w, "the note changed", 412)
			return
		}
		validate()
		ifv = 0
	} else {
		validate()
	}
	n, st, err := dbPut(id, t, ifv, true)
	// the cache forgets the note whatever the answer: a write without an answer may still take
	// effect in the store; the next read takes the note from the store
	a.forget(id, err != nil || st/100 == 5 || st == 0)
	switch {
	case err != nil || st/100 == 5 || st == 0:
		http.Error(w, fmt.Sprintf("store: %d %v", st, err), 503)
		return
	case st == 404:
		http.Error(w, "no such note", 404)
		return
	case st == 412:
		http.Error(w, "the note changed", 412)
		return
	case st != 200:
		http.Error(w, fmt.Sprintf("store: %d", st), 500)
		return
	}
	a.answer(w, 200, id, n)
}

func (a *api) del(w http.ResponseWriter, id string) {
	_, st, err := call("DELETE", "/kv/note:"+id, nil)
	a.forget(id, err != nil || st/100 == 5 || st == 0)
	switch {
	case err != nil || st/100 == 5:
		http.Error(w, fmt.Sprintf("store: %d %v", st, err), 503)
		return
	case st == 404:
		http.Error(w, "no such note", 404)
		return
	}
	w.WriteHeader(204)
}

// forget drops the cache's copy of a note after a write to it; after a write without an answer
// (unknown) the note is not cached again.
func (a *api) forget(id string, unknown bool) {
	a.mu.Lock()
	delete(a.cache, id)
	if unknown {
		a.uncached[id] = true
	}
	a.mu.Unlock()
}

func (a *api) create(w http.ResponseWriter, r *http.Request) {
	t, ok := title(r)
	if !ok {
		http.Error(w, "a title", 400)
		return
	}
	b, st, err := call("POST", "/seq", nil)
	if err != nil || st != 200 {
		http.Error(w, fmt.Sprintf("store: %d %v", st, err), 503)
		return
	}
	id := string(b)
	n, st, err := dbPut(id, t, 0, false)
	if err != nil || st != 200 {
		http.Error(w, fmt.Sprintf("store: %d %v", st, err), 503)
		return
	}
	a.answer(w, 201, id, n)
}

func (a *api) list(w http.ResponseWriter) {
	b, st, err := call("GET", "/kv", nil)
	if err != nil || st != 200 {
		http.Error(w, fmt.Sprintf("store: %d %v", st, err), 503)
		return
	}
	var kv map[string]rec
	if err := json.Unmarshal(b, &kv); err != nil {
		http.Error(w, err.Error(), 500)
		return
	}
	out := []note{}
	for k, r := range kv {
		if id, ok := strings.CutPrefix(k, "note:"); ok {
			out = append(out, note{ID: id, Title: r.Value, Version: r.Version})
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].ID < out[j].ID })
	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(out)
}

func runAPI(bug string) {
	a := &api{bug: bug, cache: map[string]rec{}, last: map[string]rec{}, uncached: map[string]bool{}}
	mux := http.NewServeMux()
	mux.HandleFunc("/notes", func(w http.ResponseWriter, r *http.Request) {
		switch r.Method {
		case "POST":
			a.create(w, r)
		case "GET":
			a.list(w)
		default:
			http.Error(w, "method", 405)
		}
	})
	mux.HandleFunc("/notes/", func(w http.ResponseWriter, r *http.Request) {
		id := strings.TrimPrefix(r.URL.Path, "/notes/")
		switch r.Method {
		case "GET":
			a.get(w, id)
		case "PUT":
			a.put(w, r, id)
		case "DELETE":
			a.del(w, id)
		default:
			http.Error(w, "method", 405)
		}
	})
	mux.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) { fmt.Fprintln(w, "ok") })
	log.Printf("notes api (bug %q) on 127.0.0.1:8080", bug)
	log.Fatal(http.ListenAndServe("127.0.0.1:8080", mux))
}
