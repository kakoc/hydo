// kec: the test client of the Kestra example, for hydo's workload, and the HTTP receiver that the
// flow's tasks call (Kestra's core http.Request task).
//
//	kec rcv          the receiver: POST /hit?e=<execution>&n=<n>&p=<a|b> appends
//	                 "<n> <execution> <p> <wall ns> <monotonic ns> <boot id>" to $KEC_RCV_LOG
//	                 (synced); GET /hits returns the file
//	kec init         wait for the API, then create (or update) the flow aa.lim: a concurrency limit
//	                 of $KEC_LIMIT running executions (behavior QUEUE), and three tasks: a call of
//	                 the receiver (a), a sleep of one second, a second call (b)
//	kec exec <id>    start one execution of aa.lim with the input n=<id>; acknowledged when Kestra
//	                 answers 200 with the execution's id
//	kec check        the final check: every acknowledged execution ends, its tasks ran, no more
//	                 than the limit of executions ran at once, and a new execution still starts
//	kec states       list every execution of aa/lim that has not ended, and count them by state
//	kec counter      print Kestra's concurrency counter of aa/lim; kec reset sets it to 0
//	kec ready        exit 0 when the API answers
package main

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"mime/multipart"
	"net/http"
	"os"
	"sort"
	"strings"
	"sync"
	"time"
)

var (
	api     = envDef("KEC_API", "http://kestra:8080")
	user    = envDef("KEC_USER", "admin@kestra.io")
	pass    = envDef("KEC_PASS", "Admin1234!")
	rcvURL  = envDef("KEC_RCV", "http://rcv:8000")
	rcvHost = envDef("KEC_RCV_IN_FLOW", "http://rcv:8000")
	dir     = envDef("KEC_DIR", "/data/kec")
	limit   = atoiDef(envDef("KEC_LIMIT", "1"), 1)
	sleep   = envDef("KEC_SLEEP", "PT1S")
	journal = dir + "/outcomes"
	httpc   = &http.Client{Timeout: 30 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: kec rcv | init | exec <id> | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "rcv":
		rcv()
	case "init":
		os.Exit(initFlow())
	case "exec":
		os.Exit(execOne(os.Args[2]))
	case "check":
		os.Exit(check())
	case "states":
		listStates()
	case "counter":
		st, b, _ := call("GET", "/api/v1/main/concurrency-limit/aa/lim", "", nil)
		fmt.Println(st, short(b))
	case "reset":
		st, b, _ := call("PUT", "/api/v1/main/concurrency-limit", "application/json", []byte(`{"namespace":"aa","flowId":"lim","running":0}`))
		fmt.Println(st, short(b))
	case "ready":
		st, _, err := call("GET", "/api/v1/main/flows/search?size=1", "", nil)
		if st != 200 {
			fmt.Println("not ready", st, err)
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

var bootID string

func rcv() {
	log := envDef("KEC_RCV_LOG", "/rcv/hits")
	b, _ := os.ReadFile("/proc/sys/kernel/random/boot_id")
	bootID = strings.TrimSpace(string(b))
	var mu sync.Mutex
	http.HandleFunc("/hit", func(w http.ResponseWriter, r *http.Request) {
		q := r.URL.Query()
		mu.Lock()
		appendSynced(log, fmt.Sprintf("%s %s %s %d %s %s", q.Get("n"), q.Get("e"), q.Get("p"), time.Now().UnixNano(), uptimeNs(), bootID))
		mu.Unlock()
		w.WriteHeader(200)
	})
	http.HandleFunc("/hits", func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		b, _ := os.ReadFile(log)
		mu.Unlock()
		w.Write(b)
	})
	fmt.Println(http.ListenAndServe(":8000", nil))
	os.Exit(1)
}

func auth() string {
	return "Basic " + base64.StdEncoding.EncodeToString([]byte(user+":"+pass))
}

func call(method, path, ctype string, body []byte) (int, []byte, error) {
	var rd io.Reader
	if body != nil {
		rd = bytes.NewReader(body)
	}
	req, _ := http.NewRequest(method, api+path, rd)
	req.Header.Set("Authorization", auth())
	if ctype != "" {
		req.Header.Set("Content-Type", ctype)
	}
	r, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	return r.StatusCode, b, nil
}

func short(b []byte) string {
	s := strings.TrimSpace(string(b))
	return s[:min(300, len(s))]
}

func flowYAML() string {
	return fmt.Sprintf(`id: lim
namespace: aa
concurrency:
  limit: %d
  behavior: QUEUE
inputs:
  - id: n
    type: STRING
    defaults: "0"
tasks:
  - id: a
    type: io.kestra.plugin.core.http.Request
    method: POST
    uri: "%s/hit?e={{ execution.id }}&n={{ inputs.n }}&p=a"
    retry:
      type: constant
      interval: PT1S
      maxAttempts: 10
  - id: s
    type: io.kestra.plugin.core.flow.Sleep
    duration: %s
  - id: b
    type: io.kestra.plugin.core.http.Request
    method: POST
    uri: "%s/hit?e={{ execution.id }}&n={{ inputs.n }}&p=b"
    retry:
      type: constant
      interval: PT1S
      maxAttempts: 10
`, limit, rcvHost, sleep, rcvHost)
}

func waitAPI(d time.Duration) bool {
	end := time.Now().Add(d)
	for time.Now().Before(end) {
		if st, _, _ := call("GET", "/api/v1/main/flows/search?size=1", "", nil); st == 200 {
			return true
		}
		time.Sleep(2 * time.Second)
	}
	return false
}

func initFlow() int {
	if !waitAPI(280 * time.Second) {
		fmt.Println("init: the API did not answer")
		return 1
	}
	for i := 0; i < 20; i++ {
		st, b, err := call("POST", "/api/v1/main/flows", "application/x-yaml", []byte(flowYAML()))
		if st == 200 || st == 201 {
			return 0
		}
		if st == 409 || st == 422 && strings.Contains(string(b), "exists") {
			st2, b2, _ := call("PUT", "/api/v1/main/flows/aa/lim", "application/x-yaml", []byte(flowYAML()))
			if st2 == 200 {
				return 0
			}
			fmt.Println("init: update", st2, short(b2))
		} else {
			fmt.Println("init: create", st, err, short(b))
		}
		time.Sleep(3 * time.Second)
	}
	return 1
}

func execOne(id string) int {
	var buf bytes.Buffer
	mw := multipart.NewWriter(&buf)
	mw.WriteField("n", id)
	mw.Close()
	st, b, err := call("POST", "/api/v1/main/executions/aa/lim", mw.FormDataContentType(), buf.Bytes())
	var resp struct {
		ID string `json:"id"`
	}
	json.Unmarshal(b, &resp)
	switch {
	case st == 200 && resp.ID != "":
		record(journal, "x"+id, "ack", resp.ID)
		event("kestra.exec_acked")
		return 0
	case st >= 400 && st < 500:
		record(journal, "x"+id, "failed", "")
	default:
		record(journal, "x"+id, "unknown", "")
	}
	fmt.Println("exec", id, st, err, short(b))
	return 1
}

type execution struct {
	ID    string `json:"id"`
	State struct {
		Current   string `json:"current"`
		Histories []struct {
			State string `json:"state"`
			Date  string `json:"date"`
		} `json:"histories"`
	} `json:"state"`
}

func getExec(id string) (*execution, int) {
	st, b, _ := call("GET", "/api/v1/main/executions/"+id, "", nil)
	if st != 200 {
		return nil, st
	}
	var e execution
	if json.Unmarshal(b, &e) != nil {
		return nil, 0
	}
	return &e, 200
}

func terminal(s string) bool {
	switch s {
	case "SUCCESS", "WARNING", "FAILED", "KILLED", "CANCELLED", "SKIPPED", "RETRIED":
		return true
	}
	return false
}

type hit struct {
	n, e, p string
	mono    int64
	boot    string
}

func hits() ([]hit, error) {
	r, err := httpc.Get(rcvURL + "/hits")
	if err != nil {
		return nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	var out []hit
	for _, l := range strings.Split(string(b), "\n") {
		f := strings.Fields(l)
		if len(f) < 6 {
			continue
		}
		var h hit
		h.n, h.e, h.p, h.boot = f[0], f[1], f[2], f[5]
		fmt.Sscanf(f[4], "%d", &h.mono)
		out = append(out, h)
	}
	return out, nil
}

// maxOverlap: the most executions that were between their first call a and their last call b at
// one time, by the receiver's monotonic clock (within one boot of the guest).
func maxOverlap(hs []hit) (int, []string) {
	type iv struct {
		s, e int64
		id   string
	}
	first, last := map[string]hit{}, map[string]hit{}
	for _, h := range hs {
		if h.p == "a" {
			if f, ok := first[h.e]; !ok || (f.boot == h.boot && h.mono < f.mono) {
				first[h.e] = h
			}
		}
		if h.p == "b" {
			if l, ok := last[h.e]; !ok || (l.boot == h.boot && h.mono > l.mono) {
				last[h.e] = h
			}
		}
	}
	byBoot := map[string][]iv{}
	for e, a := range first {
		b, ok := last[e]
		if !ok || b.boot != a.boot {
			continue
		}
		byBoot[a.boot] = append(byBoot[a.boot], iv{a.mono, b.mono, e})
	}
	best, bestIDs := 0, []string(nil)
	for _, ivs := range byBoot {
		for _, x := range ivs {
			var at []string
			for _, y := range ivs {
				if y.s <= x.s && x.s <= y.e {
					at = append(at, y.id)
				}
			}
			if len(at) > best {
				best, bestIDs = len(at), at
			}
		}
	}
	sort.Strings(bestIDs)
	return best, bestIDs
}

func check() int {
	if !waitAPI(300 * time.Second) {
		fmt.Println("check: the API did not answer in 300 s")
		return 2
	}
	ids, oc, sid := outcomes(journal)
	var acked []string
	nUnknown := 0
	for _, id := range ids {
		switch oc[id] {
		case "ack":
			acked = append(acked, id)
		case "unknown":
			nUnknown++
		}
	}
	// every acknowledged execution should end: one at a time, about 2 s each
	// a restarted Kestra resumes its running executions after minutes (366 s on Docker)
	wait := time.Duration(atoiDef(os.Getenv("KEC_WAIT_S"), 900)) * time.Second
	end := time.Now().Add(wait)
	states := map[string]*execution{}
	for {
		open := 0
		for _, id := range acked {
			if e := states[id]; e != nil && terminal(e.State.Current) {
				continue
			}
			e, st := getExec(sid[id])
			if st == 200 {
				states[id] = e
				if !terminal(e.State.Current) {
					open++
				}
			} else {
				open++
			}
		}
		if open == 0 || time.Now().After(end) {
			break
		}
		time.Sleep(3 * time.Second)
	}
	// executions whose creation was not acknowledged may still run: wait until none is left
	for qend := time.Now().Add(time.Duration(60+3*nUnknown) * time.Second); time.Now().Before(qend); time.Sleep(3 * time.Second) {
		if listStatesN(false) == 0 {
			break
		}
	}
	// a new execution must still start and end (a slot that was never released keeps it queued)
	probe := ""
	var pb bytes.Buffer
	mw := multipart.NewWriter(&pb)
	mw.WriteField("n", "probe")
	mw.Close()
	for i := 0; i < 10 && probe == ""; i++ {
		st, b, _ := call("POST", "/api/v1/main/executions/aa/lim", mw.FormDataContentType(), pb.Bytes())
		var resp struct {
			ID string `json:"id"`
		}
		json.Unmarshal(b, &resp)
		if st == 200 {
			probe = resp.ID
		} else {
			time.Sleep(3 * time.Second)
		}
	}
	probeState := "not created"
	if probe != "" {
		pend := time.Now().Add(90 * time.Second)
		for time.Now().Before(pend) {
			if e, st := getExec(probe); st == 200 {
				probeState = e.State.Current
				if terminal(probeState) {
					break
				}
			}
			time.Sleep(3 * time.Second)
		}
	}
	hs, herr := hits()
	if herr != nil {
		fmt.Println("check: the receiver did not answer:", herr)
		return 2
	}
	ran := map[string]map[string]int{}
	for _, h := range hs {
		if ran[h.e] == nil {
			ran[h.e] = map[string]int{}
		}
		ran[h.e][h.p]++
	}
	bad := 0
	var lost, stuck, noTask, failed []string
	for _, id := range acked {
		e := states[id]
		switch {
		case e == nil:
			lost = append(lost, id+"="+sid[id])
		case !terminal(e.State.Current):
			stuck = append(stuck, fmt.Sprintf("%s=%s:%s", id, sid[id], e.State.Current))
		case e.State.Current == "SUCCESS" && (ran[sid[id]]["a"] == 0 || ran[sid[id]]["b"] == 0):
			noTask = append(noTask, id+"="+sid[id])
		case e.State.Current != "SUCCESS":
			failed = append(failed, fmt.Sprintf("%s:%s", id, e.State.Current))
		}
	}
	if len(lost) > 0 {
		bad++
		fmt.Printf("acknowledged executions that Kestra does not know: %s\n", strings.Join(lost, ", "))
	}
	if len(stuck) > 0 {
		bad++
		fmt.Printf("acknowledged executions that did not end in %.0f s: %s\n", wait.Seconds(), strings.Join(stuck, ", "))
	}
	if len(noTask) > 0 {
		bad++
		fmt.Printf("executions that ended SUCCESS without their tasks' calls: %s\n", strings.Join(noTask, ", "))
	}
	if probe == "" || !terminal(probeState) {
		bad++
		fmt.Printf("a new execution after the faults did not end in 90 s: %s (%s)\n", probe, probeState)
	}
	ov, ovIDs := maxOverlap(hs)
	if ov > limit {
		bad++
		fmt.Printf("%d executions ran at once (limit %d): %s\n", ov, limit, strings.Join(ovIDs, ", "))
	}
	twice := 0
	for _, m := range ran {
		if m["a"] > 1 || m["b"] > 1 {
			twice++
		}
	}
	// Kestra's own counter and the executions that have not ended, for the diagnosis
	{
		st, b, _ := call("GET", "/api/v1/main/concurrency-limit/aa/lim", "", nil)
		fmt.Printf("Kestra's concurrency counter: %d %s\n", st, short(b))
		listStates()
	}
	fmt.Printf("%d acknowledged executions (%d unknown), %d lost, %d not ended, %d ended in another state than SUCCESS (%s), %d tasks missing, at most %d at once (limit %d), %d executions with a task call twice, probe %s\n",
		len(acked), nUnknown, len(lost), len(stuck), len(failed), strings.Join(failed, " "), len(noTask), ov, limit, twice, probeState)
	if bad > 0 {
		return 1
	}
	return 0
}

// states pages through the executions of aa/lim (the search API) and prints the count of each state
// and every execution that has not ended, with its state history.
func listStates() { listStatesN(true) }

// listStatesN returns the number of executions of aa/lim that have not ended; print: list them.
func listStatesN(print bool) int {
	count := map[string]int{}
	var open []string
	for page := 1; page <= 50; page++ {
		st, b, err := call("GET", fmt.Sprintf("/api/v1/main/executions/search?filters%%5Bnamespace%%5D%%5BEQUALS%%5D=aa&filters%%5BflowId%%5D%%5BEQUALS%%5D=lim&size=100&page=%d", page), "", nil)
		if st != 200 {
			fmt.Println("states: search", st, err, short(b))
			return -1
		}
		var r struct {
			Results []execution `json:"results"`
			Total   int         `json:"total"`
		}
		json.Unmarshal(b, &r)
		for _, e := range r.Results {
			count[e.State.Current]++
			if !terminal(e.State.Current) {
				var h []string
				for _, x := range e.State.Histories {
					h = append(h, x.State+"@"+x.Date)
				}
				open = append(open, e.ID+" "+strings.Join(h, " "))
			}
		}
		if len(r.Results) < 100 {
			break
		}
	}
	if print {
		for _, o := range open {
			fmt.Println("  not ended:", o)
		}
		fmt.Printf("executions of aa/lim by state: %v, %d not ended\n", count, len(open))
	}
	return len(open)
}
