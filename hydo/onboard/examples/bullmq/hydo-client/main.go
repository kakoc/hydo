// bqc: the test client of the BullMQ example, for hydo's workload. It adds jobs through the test
// application's API (bqa api), and its drain turns the workers' effects file into the messages
// history "jobs" and reads back each job's final state.
//
//	bqc add <name> <id>   add one job (name job or flaky) with jobId <id>; retries reuse the id
//	bqc drain             wait until the queue has no waiting, active or delayed job, then record
//	                      every start and completion of the effects file and read back each job
//	bqc retries           the check of flaky: no job ran more than its 3 attempts (plus one stall)
//	bqc ready             exit 0 when the API answers
package main

import (
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"sort"
	"strings"
	"time"
)

var (
	api     = envDef("BQC_API", "http://api:3000")
	fx      = envDef("BQC_FX", "/data/vol/fx/effects")
	dir     = envDef("BQC_DIR", "/data/bqc")
	journal = dir + "/outcomes"
	jflaky  = dir + "/flaky"
	hist    = "jobs"
	queue   = "hydo"
	httpc   = &http.Client{Timeout: 10 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: bqc add <name> <id> | drain | retries | ready | job <id>")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "add":
		os.Exit(add(os.Args[2], os.Args[3]))
	case "drain":
		os.Exit(drain())
	case "retries":
		os.Exit(retries())
	case "job":
		st, j, raw := getJob(os.Args[2])
		fmt.Println(st, j.State, raw)
	case "ready":
		st, _, err := call("GET", "/health")
		if st != 200 {
			fmt.Println("not ready", st, err)
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

func call(method, path string) (int, []byte, error) {
	req, _ := http.NewRequest(method, api+path, nil)
	r, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	return r.StatusCode, b, nil
}

// add: one job; BullMQ answers an add of an existing jobId with that job, so a retry after an
// unanswered attempt is safe.
func add(name, id string) int {
	proc := cmdID()
	isJob := name == "job"
	if isJob {
		hrec(hist, proc, "invoke", "send", queue, id)
		appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
	}
	keep := func(oc string) {
		if isJob {
			record(journal, id, oc, id)
		} else {
			appendSynced(jflaky, id+" "+oc+" "+id)
		}
	}
	for i, wait := range []time.Duration{0, time.Second, 2 * time.Second, 4 * time.Second} {
		time.Sleep(wait)
		st, b, err := call("POST", "/add?name="+name+"&id="+url.QueryEscape(id))
		switch {
		case st == 200:
			if isJob {
				hrec(hist, proc, "ok", "send", queue, id+";o="+enc(id))
			}
			keep("ack")
			event("bullmq.add_acked")
			return 0
		case st >= 400 && st < 500:
			if isJob {
				hrec(hist, proc, "fail", "send", queue, id)
			}
			keep("failed")
			fmt.Println("add", id, st, strings.TrimSpace(string(b)))
			return 1
		default:
			fmt.Println("add", id, "try", i, st, err, strings.TrimSpace(string(b)))
		}
	}
	if isJob {
		hrec(hist, proc, "info", "send", queue, id)
	}
	keep("unknown")
	return 1
}

type jobInfo struct {
	State        string `json:"state"`
	AttemptsMade int    `json:"attemptsMade"`
	Stalled      int    `json:"stalledCounter"`
	FailedReason string `json:"failedReason"`
}

func getJob(id string) (int, jobInfo, string) {
	var j jobInfo
	st, b, err := call("GET", "/job?id="+url.QueryEscape(id))
	if err != nil {
		return 0, j, err.Error()
	}
	json.Unmarshal(b, &j)
	raw := strings.TrimSpace(string(b))
	return st, j, raw[:min(300, len(raw))]
}

// pendingJobs: the queue's waiting, active, delayed and paused jobs (-1: no answer).
func pendingJobs() (int, string) {
	st, b, _ := call("GET", "/counts")
	if st != 200 {
		return -1, ""
	}
	var c map[string]int
	if json.Unmarshal(b, &c) != nil {
		return -1, ""
	}
	n := 0
	for _, k := range []string{"wait", "waiting", "active", "delayed", "prioritized", "waiting-children", "paused"} {
		n += c[k]
	}
	return n, strings.TrimSpace(string(b))
}

type step struct{ kind, id, name, attempt, who, rest string }

func steps() []step {
	var out []step
	for _, l := range readLines(fx) {
		f := strings.Fields(l)
		if len(f) < 5 {
			continue
		}
		s := step{kind: f[0], id: f[1], name: f[2], attempt: f[3], who: f[len(f)-2]}
		if len(f) > 6 {
			s.rest = strings.Join(f[4:len(f)-2], " ")
		}
		out = append(out, s)
	}
	return out
}

// drain waits until the queue is empty for 10 s (the workers' stalled check moves the jobs of a
// killed worker back after lockDuration 15 s + stalledInterval 10 s), then writes the history of
// the effects file in its order and one status record per job id.
func drain() int {
	const proc = 100000
	hrec(hist, proc, "invoke", "sub", queue, "-", "from=start")
	hrec(hist, proc, "ok", "sub", queue, "-", "from=start")
	deadline := uptime() + 240
	emptySince := -1.0
	counts := ""
	for uptime() < deadline {
		n, c := pendingJobs()
		counts = c
		if n == 0 {
			if emptySince < 0 {
				emptySince = uptime()
			}
			if uptime()-emptySince >= 10 {
				break
			}
		} else {
			emptySince = -1
		}
		time.Sleep(2 * time.Second)
	}
	if emptySince < 0 || uptime()-emptySince < 10 {
		consoleLine("bqc: the queue was not empty within the deadline: " + counts)
	}
	// The workers' steps as the history's receives and acknowledgements. A process number per
	// worker container; each start is a receive, each completion its acknowledgement.
	procs := map[string]int{}
	work := map[string]int{}
	for _, s := range steps() {
		if s.name != "job" {
			continue
		}
		p, ok := procs[s.who]
		if !ok {
			p = 60000 + len(procs)
			procs[s.who] = p
		}
		item := fmt.Sprintf("%s;h=%s;n=%s", s.id, enc(s.who), attemptN(s.attempt))
		switch s.kind {
		case "start":
			hrec(hist, p, "invoke", "recv", queue, "-")
			hrec(hist, p, "ok", "recv", queue, "-", item)
		case "work":
			work[s.id]++
		case "completed":
			hrec(hist, p, "invoke", "ack", queue, "-", item)
			hrec(hist, p, "ok", "ack", queue, "-", item)
		}
	}
	hrec(hist, proc, "ok", "drained", queue, "-")
	ids, oc, _ := outcomes(journal)
	var inv, items []string
	for _, id := range ids {
		if oc[id] != "ack" && oc[id] != "unknown" {
			continue
		}
		st, j, raw := getJob(id)
		item := id + ";o=" + enc(id)
		switch {
		case st == 0 || st >= 500:
			continue
		case st == 404:
			item += ";s=info"
		case j.State == "completed":
			item += ";s=ok"
		case j.State == "failed":
			item += ";s=fail;e=" + enc(j.FailedReason)
		default:
			item += ";s=info"
		}
		item += fmt.Sprintf(";f=%d", min(work[id], 1))
		inv = append(inv, id)
		items = append(items, item)
		if oc[id] == "ack" && (j.State != "completed" || work[id] != 1) {
			consoleLine(fmt.Sprintf("bqc: job %s: %d %s; work steps %d", id, st, raw, work[id]))
		}
	}
	const sproc = 100001
	for i := 0; i < len(inv); i += 20 {
		j := min(i+20, len(inv))
		hrec(hist, sproc, "invoke", append([]string{"status", queue}, inv[i:j]...)...)
		hrec(hist, sproc, "ok", append([]string{"status", queue}, items[i:j]...)...)
	}
	return 0
}

func attemptN(a string) string { return fmt.Sprint(atoiDef(a, 0) + 1) }

// retries: each acknowledged flaky job ends failed, with at most 3 attempts made, and its
// processor ran at most 3 + maxStalledCount (1) times.
func retries() int {
	save := os.Getenv("HYDO_OUTCOMES")
	os.Setenv("HYDO_OUTCOMES", "")
	ids, oc, _ := outcomes(jflaky)
	os.Setenv("HYDO_OUTCOMES", save)
	tries := map[string]int{}
	for _, s := range steps() {
		if s.name == "flaky" && s.kind == "start" {
			tries[s.id]++
		}
	}
	sort.Strings(ids)
	bad, n := 0, 0
	for _, id := range ids {
		if oc[id] != "ack" {
			continue
		}
		n++
		st, j, raw := getJob(id)
		if st == 200 && (j.AttemptsMade > 3 || tries[id] > 4 || j.State == "completed") {
			bad++
			fmt.Printf("flaky job %s: %d starts, %s\n", id, tries[id], raw)
		}
	}
	fmt.Printf("%d acknowledged flaky jobs, %d broke the attempts limit\n", n, bad)
	if bad > 0 {
		return 100
	}
	return 0
}

func consoleLine(s string) {
	fmt.Println(s)
	f, err := os.OpenFile("/dev/console", os.O_WRONLY|os.O_APPEND, 0o644)
	if err != nil {
		return
	}
	defer f.Close()
	fmt.Fprintln(f, s)
}
