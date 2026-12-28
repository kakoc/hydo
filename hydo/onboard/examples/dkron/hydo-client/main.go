// dkc: the test client of the Dkron example, for hydo's workload, and the HTTP receiver that the
// jobs call (Dkron's http executor).
//
//	dkc rcv          the receiver: POST /hit?job=<name> appends "<job> <wall ns> <monotonic ns>" to
//	                 $DKC_RCV_LOG (synced); GET /hits returns the file
//	dkc init         wait for a leader, then create the cron jobs c1..c3 (every 5 s, on the 5 s
//	                 ticks) and the manual job m
//	dkc job <id>     create the cron job w<id> (every 5 s); acknowledged when Dkron answers 201
//	dkc run <id>     run the manual job m once (POST /v1/jobs/m/run); acknowledged on 202
//	dkc check        the final check: every acknowledged job exists, every cron job runs again after
//	                 the faults, no tick of a job ran twice, and the manual job ran at least once
//	                 per acknowledged run
//	dkc leader       print the leader's node name
//	dkc ready <host> exit 0 when the node answers /health
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"sort"
	"strings"
	"sync"
	"time"
)

var (
	servers = strings.Split(envDef("DKC_SERVERS", "s1:8080,s2:8080,s3:8080"), ",")
	rcvURL  = envDef("DKC_RCV", "http://rcv:8000")
	dir     = envDef("DKC_DIR", "/data/dkc")
	journal = dir + "/outcomes"
	httpc   = &http.Client{Timeout: 10 * time.Second}
	cronJob = envDef("DKC_SCHEDULE", "*/5 * * * * *")
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: dkc rcv | init | job <id> | run <id> | check | leader | ready <host>")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "rcv":
		rcv()
	case "init":
		os.Exit(initJobs())
	case "job":
		os.Exit(job(os.Args[2]))
	case "run":
		os.Exit(run(os.Args[2]))
	case "check":
		os.Exit(check())
	case "leader":
		os.Exit(leader())
	case "ready":
		r, err := httpc.Get("http://" + os.Args[2] + "/health")
		if err != nil || r.StatusCode != 200 {
			fmt.Println("not ready", err)
			os.Exit(1)
		}
		r.Body.Close()
	default:
		os.Exit(2)
	}
}

func rcv() {
	log := envDef("DKC_RCV_LOG", "/rcv/hits")
	b, _ := os.ReadFile("/proc/sys/kernel/random/boot_id")
	bootID = strings.TrimSpace(string(b))
	var mu sync.Mutex
	http.HandleFunc("/hit", func(w http.ResponseWriter, r *http.Request) {
		job := r.URL.Query().Get("job")
		mu.Lock()
		appendSynced(log, fmt.Sprintf("%s %d %s %s", job, time.Now().UnixNano(), uptimeNs(), bootID))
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

// call tries each server in turn until one answers (any node forwards writes to the leader).
func call(method, path string, body any) (int, []byte, error) {
	var last error
	for _, s := range servers {
		var rd io.Reader
		if body != nil {
			b, _ := json.Marshal(body)
			rd = bytes.NewReader(b)
		}
		req, _ := http.NewRequest(method, "http://"+s+path, rd)
		req.Header.Set("Content-Type", "application/json")
		r, err := httpc.Do(req)
		if err != nil {
			last = err
			continue
		}
		b, _ := io.ReadAll(r.Body)
		r.Body.Close()
		if r.StatusCode >= 500 {
			last = fmt.Errorf("%s %d %s", s, r.StatusCode, short(b))
			continue
		}
		return r.StatusCode, b, nil
	}
	return 0, nil, last
}

func short(b []byte) string {
	s := strings.TrimSpace(string(b))
	return s[:min(300, len(s))]
}

func jobDef(name, schedule string) map[string]any {
	conc := "forbid"
	if schedule == "@manually" {
		conc = "allow" // every acknowledged manual run must run, also while another one runs
	}
	return map[string]any{
		"name": name, "schedule": schedule, "concurrency": conc, "retries": 0,
		"tags":     map[string]string{"role": "dkron:1"}, // one node runs each execution
		"executor": "http",
		"executor_config": map[string]string{"method": "POST", "url": rcvURL + "/hit?job=" + name,
			"timeout": "5", "expectCode": "200", "headers": "[]", "body": ""},
	}
}

func initJobs() int {
	end := time.Now().Add(280 * time.Second)
	for {
		st, b, err := call("GET", "/v1/leader", nil)
		if st == 200 {
			fmt.Println("leader:", short(b))
			break
		}
		if time.Now().After(end) {
			fmt.Println("no leader:", st, err)
			return 1
		}
		time.Sleep(3 * time.Second)
	}
	for _, j := range []map[string]any{jobDef("c1", cronJob), jobDef("c2", cronJob), jobDef("c3", cronJob), jobDef("m", "@manually")} {
		for {
			st, b, err := call("POST", "/v1/jobs", j)
			if st == 201 || st == 200 {
				break
			}
			if time.Now().After(end) {
				fmt.Println("job", j["name"], st, err, short(b))
				return 1
			}
			time.Sleep(2 * time.Second)
		}
	}
	fmt.Println("jobs c1 c2 c3 m created")
	return 0
}

func job(id string) int {
	st, b, err := call("POST", "/v1/jobs", jobDef("w"+id, cronJob))
	switch {
	case st == 201 || st == 200:
		record(journal, "w"+id, "ack", "")
		event("dkron.job_acked")
		return 0
	case st >= 400 && st < 500:
		record(journal, "w"+id, "failed", "")
	default:
		record(journal, "w"+id, "unknown", "")
	}
	fmt.Println("job", id, st, err, short(b))
	return 1
}

func run(id string) int {
	st, b, err := call("POST", "/v1/jobs/m/run", nil)
	switch {
	case st == 202 || st == 200:
		record(journal, "r"+id, "ack", "")
		event("dkron.run_acked")
		return 0
	case st >= 400 && st < 500:
		record(journal, "r"+id, "failed", "")
	default:
		record(journal, "r"+id, "unknown", "")
	}
	fmt.Println("run", id, st, err, short(b))
	return 1
}

func leader() int {
	st, b, _ := call("GET", "/v1/leader", nil)
	if st != 200 {
		return 1
	}
	var m struct {
		Name string `json:"Name"`
	}
	json.Unmarshal(b, &m)
	if m.Name == "" {
		return 1
	}
	fmt.Println(m.Name)
	return 0
}

var bootID string

type hit struct {
	wall, mono int64
	boot       string // monotonic times compare only within one boot
}

func hits() (map[string][]hit, error) {
	r, err := httpc.Get(rcvURL + "/hits")
	if err != nil {
		return nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	out := map[string][]hit{}
	for _, l := range strings.Split(string(b), "\n") {
		var j string
		var h hit
		if n, _ := fmt.Sscanf(l, "%s %d %d %s", &j, &h.wall, &h.mono, &h.boot); n >= 3 {
			out[j] = append(out[j], h)
		}
	}
	return out, nil
}

func check() int {
	var jobs []struct {
		Name string `json:"name"`
	}
	end := time.Now().Add(120 * time.Second)
	for {
		st, b, err := call("GET", "/v1/jobs", nil)
		if st == 200 && json.Unmarshal(b, &jobs) == nil {
			break
		}
		if time.Now().After(end) {
			fmt.Println("no answer:", st, err)
			return 2
		}
		time.Sleep(3 * time.Second)
	}
	have := map[string]bool{}
	for _, j := range jobs {
		have[j.Name] = true
	}
	bad := 0
	idl, oc, _ := outcomes(journal)
	var lost []string
	nJobs, nRuns, nRunsUnknown := 0, 0, 0
	cron := []string{"c1", "c2", "c3"}
	for _, id := range idl {
		switch {
		case strings.HasPrefix(id, "w"):
			if oc[id] == "ack" {
				nJobs++
				if !have[id] {
					lost = append(lost, id)
				}
			}
			if have[id] {
				cron = append(cron, id)
			}
		case strings.HasPrefix(id, "r"):
			if oc[id] == "ack" {
				nRuns++
			} else if oc[id] == "unknown" {
				nRunsUnknown++
			}
		}
	}
	if len(lost) > 0 {
		// a follower answers from its own copy of the store, which can lag right after the
		// faults: report the servers now, and count only the jobs still missing after the wait
		perServer(lost)
	}
	// Liveness: every cron job runs again after the faults (two ticks plus slack).
	t0 := time.Now().UnixNano()
	var h map[string][]hit
	var err error
	var silent []string
	lend := time.Now().Add(45 * time.Second)
	for {
		time.Sleep(5 * time.Second)
		if h, err = hits(); err != nil {
			if time.Now().After(lend) {
				fmt.Println("receiver:", err)
				return 2
			}
			continue
		}
		silent = nil
		for _, j := range cron {
			ran := false
			for _, x := range h[j] {
				if x.wall > t0 {
					ran = true
				}
			}
			if !ran {
				silent = append(silent, j)
			}
		}
		if len(silent) == 0 || time.Now().After(lend) {
			break
		}
	}
	if len(lost) > 0 {
		fmt.Println("the same, 45 s or more after the faults:")
		perServer(lost)
		var still []string
		for _, j := range lost {
			if st, _, _ := call("GET", "/v1/jobs/"+j, nil); st != 200 {
				still = append(still, j)
			}
		}
		lost = still
		if len(lost) > 0 {
			bad++
			fmt.Printf("acknowledged jobs missing 45 s after the faults: %s\n", strings.Join(lost, " "))
		}
	}
	if len(silent) > 0 {
		bad++
		sort.Strings(silent)
		cronOfLeader(silent)
		fmt.Printf("jobs that did not run in the 45 s after the faults: %s\n", strings.Join(silent, " "))
	}
	// One tick, one run: two runs of a 5 s cron job less than 1.5 s apart (guest monotonic time).
	var dups []string
	for j, all := range h {
		if j == "m" {
			continue
		}
		byBoot := map[string][]hit{} // monotonic times compare only within one boot
		for _, x := range all {
			byBoot[x.boot] = append(byBoot[x.boot], x)
		}
		for _, xs := range byBoot {
			sort.Slice(xs, func(a, b int) bool { return xs[a].mono < xs[b].mono })
			for i := 1; i < len(xs); i++ {
				if d := xs[i].mono - xs[i-1].mono; d < 1_500_000_000 {
					dups = append(dups, fmt.Sprintf("%s at %s and %s (%d ms apart)", j,
						time.Unix(0, xs[i-1].wall).UTC().Format("15:04:05.000"), time.Unix(0, xs[i].wall).UTC().Format("15:04:05.000"), d/1_000_000))
				}
			}
		}
	}
	if len(dups) > 0 {
		bad++
		sort.Strings(dups)
		fmt.Printf("ticks that ran twice: %s\n", strings.Join(dups, ", "))
	}
	if len(h["m"]) < nRuns {
		bad++
		fmt.Printf("the manual job ran %d times for %d acknowledged runs (%d unknown)\n", len(h["m"]), nRuns, nRunsUnknown)
	}
	fmt.Printf("%d acknowledged jobs, %d jobs, %d acknowledged manual runs (%d unknown), %d manual hits, %d lost jobs, %d silent jobs, %d ticks twice\n",
		nJobs, len(jobs), nRuns, nRunsUnknown, len(h["m"]), len(lost), len(silent), len(dups))
	if bad > 0 {
		return 1
	}
	return 0
}

// cronOfLeader prints whether the leader's scheduler holds each job (expvar cron_entries of
// GET /debug/vars on the leader) and whether its store holds it (GET /v1/jobs/<name>).
func cronOfLeader(jobs []string) {
	st, b, _ := call("GET", "/v1/leader", nil)
	var m struct {
		Name string `json:"Name"`
	}
	json.Unmarshal(b, &m)
	if st != 200 || m.Name == "" {
		fmt.Println("no leader:", st, short(b))
		return
	}
	r, err := httpc.Get("http://" + m.Name + ":8080/debug/vars")
	if err != nil {
		fmt.Println("debug/vars:", err)
		return
	}
	defer r.Body.Close()
	var v struct {
		Cron map[string]json.RawMessage `json:"cron_entries"`
	}
	json.NewDecoder(r.Body).Decode(&v)
	for _, j := range jobs {
		_, inCron := v.Cron[j]
		st, _, _ := call("GET", "/v1/jobs/"+j, nil)
		fmt.Printf("job %s: in the store of the cluster %v (GET %d), in the scheduler of the leader %s %v (%d cron entries)\n", j, st == 200, st, m.Name, inCron, len(v.Cron))
	}
}

// perServer asks every server for each job and for its whole list (each answers from its own
// copy of the store).
func perServer(jobs []string) {
	for _, srv := range servers {
		n := -1
		if r, err := httpc.Get("http://" + srv + "/v1/jobs"); err == nil {
			var l []json.RawMessage
			if json.NewDecoder(r.Body).Decode(&l) == nil {
				n = len(l)
			}
			r.Body.Close()
		}
		var st []string
		for _, j := range jobs {
			code := 0
			if r, err := httpc.Get("http://" + srv + "/v1/jobs/" + j); err == nil {
				code = r.StatusCode
				r.Body.Close()
			}
			st = append(st, fmt.Sprintf("%s %d", j, code))
		}
		fmt.Printf("server %s: %d jobs in GET /v1/jobs; GET /v1/jobs/<name>: %s\n", srv, n, strings.Join(st, ", "))
	}
}
