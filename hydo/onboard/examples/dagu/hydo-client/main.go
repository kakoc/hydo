// dgc: the test client of the Dagu example, for hydo's workload. It talks to Dagu's REST API
// (/api/v1, basic authentication) and records every enqueued run as a HYDO-HIST record of the
// messages history "runs".
//
// Two DAGs live in Dagu's DAG folder (written by `dgc init`):
//   - job: one step that waits 2 s, then appends "<ID> <DAG_RUN_ID> work" to the effects file and
//     syncs it. max_active_runs 2, so that enqueued runs wait in the queue.
//   - flaky: one step that appends "<ID> <DAG_RUN_ID> try" and fails; retry_policy limit 2, so
//     each run tries 3 times at most and ends failed.
//
//	dgc init               write the DAGs, wait until Dagu serves them, run one trial job
//	dgc enqueue <dag> <id> enqueue one run with dagRunId <id> (retries with the same id)
//	dgc readback           wait until every acknowledged run ended, then write one status record
//	                       per acknowledged job run: its final status and the number of its effects
//	dgc retries            the check of flaky: no run tried more than 3 times (exit 100 if one did)
//	dgc ready              exit 0 when Dagu answers its health check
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
	"time"
)

var (
	api     = envDef("DGC_API", "http://10.89.0.11:8080")
	user    = envDef("DGC_USER", "hydo")
	pass    = envDef("DGC_PASS", "hydo-dagu-pass")
	dataDir = envDef("DGC_DATA", "/data/vol/dagu-data") // Dagu's /var/lib/dagu on the data disk
	dir     = envDef("DGC_DIR", "/data/dgc")
	effects = dataDir + "/fx/effects"
	journal = dir + "/outcomes"
	jflaky  = dir + "/flaky"
	hist    = "runs"
	httpc   = &http.Client{Timeout: 10 * time.Second}
)

const jobDAG = `name: job
description: one step with one effect per run (hydo)
max_active_runs: 2
params:
  ID: none
steps:
  - id: work
    run: |
      sleep 2
      echo "${ID} ${DAG_RUN_ID} work" >> /var/lib/dagu/fx/effects
      sync /var/lib/dagu/fx/effects
`

const flakyDAG = `name: flaky
description: one step that always fails, retried twice (hydo)
max_active_runs: 2
params:
  ID: none
steps:
  - id: try
    run: |
      echo "${ID} ${DAG_RUN_ID} try" >> /var/lib/dagu/fx/effects
      sync /var/lib/dagu/fx/effects
      sleep 1
      exit 1
    retry_policy:
      limit: 2
      interval_sec: 1
`

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: dgc init | enqueue <dag> <id> | readback | retries | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initDAGs())
	case "enqueue":
		os.Exit(enqueue(os.Args[2], os.Args[3]))
	case "readback":
		os.Exit(readback())
	case "retries":
		os.Exit(retries())
	case "status":
		st, label, _ := status(os.Args[2], os.Args[3])
		fmt.Println(st, label)
	case "dagfile":
		if os.Args[2] == "job" {
			fmt.Print(jobDAG)
		} else {
			fmt.Print(flakyDAG)
		}
	case "ready":
		st, _, err := call("GET", "/api/v1/health", nil)
		if st/100 != 2 {
			fmt.Println("not ready", st, err)
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

func call(method, path string, body any) (int, []byte, error) {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, api+path, rd)
	req.SetBasicAuth(user, pass)
	req.Header.Set("Content-Type", "application/json")
	r, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	return r.StatusCode, b, nil
}

func writeFile(p, s string) {
	os.MkdirAll(dirOf(p), 0o777)
	os.WriteFile(p, []byte(s), 0o666)
	os.Chmod(p, 0o666)
}

func dirOf(p string) string {
	if i := strings.LastIndexByte(p, '/'); i > 0 {
		return p[:i]
	}
	return "."
}

func initDAGs() int {
	writeFile(dataDir+"/dags/job.yaml", jobDAG)
	writeFile(dataDir+"/dags/flaky.yaml", flakyDAG)
	os.MkdirAll(dataDir+"/fx", 0o777)
	os.Chmod(dataDir+"/fx", 0o777)
	if f, err := os.OpenFile(effects, os.O_CREATE|os.O_WRONLY, 0o666); err == nil {
		f.Close()
	}
	os.Chmod(effects, 0o666)
	appendSynced(dir+"/init", "init")
	deadline := time.Now().Add(110 * time.Second)
	for time.Now().Before(deadline) {
		st, b, err := call("GET", "/api/v1/dags/job", nil)
		if st == 200 {
			break
		}
		fmt.Println("GET job", st, err, strings.TrimSpace(string(b))[:min(200, len(b))])
		time.Sleep(2 * time.Second)
	}
	st, b, err := call("POST", "/api/v1/dags/job/enqueue", map[string]any{"params": `{"ID":"trial"}`, "dagRunId": "trial"})
	fmt.Println("enqueue trial", st, err, strings.TrimSpace(string(b)))
	for time.Now().Before(deadline) {
		_, label, _ := status("job", "trial")
		if label == "succeeded" && effectCount("work")["trial"] == 1 {
			fmt.Println("trial succeeded with its effect")
			return 0
		}
		time.Sleep(time.Second)
	}
	_, label, raw := status("job", "trial")
	fmt.Println("the trial run did not succeed:", label, raw, "effects:", readLines(effects))
	return 1
}

// enqueue: one run with our own dagRunId. A network error or a 5xx answer is retried with the
// same id; a 409 after such an attempt means that the run exists (Dagu took the earlier one).
func enqueue(dag, id string) int {
	proc := cmdID()
	jr := journal
	if dag != "job" {
		jr = jflaky
	}
	if dag == "job" {
		hrec(hist, proc, "invoke", "send", dag, id)
		appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
	}
	uncertain := false
	for i, wait := range []time.Duration{0, time.Second, 2 * time.Second, 4 * time.Second} {
		time.Sleep(wait)
		st, b, err := call("POST", "/api/v1/dags/"+dag+"/enqueue", map[string]any{"params": fmt.Sprintf(`{"ID":%q}`, id), "dagRunId": id})
		switch {
		case st == 200 || (uncertain && (st == 409 || (st == 500 && strings.Contains(string(b), "already exists")))):
			// Dagu 2.31.1 answers an existing dagRunId with 500 "internal_error" and the log line
			// 'DAG "job" with ID "<id>" already exists'; the answer body says only "An unexpected
			// error occurred", so a 500 after an uncertain attempt is checked by reading the run.
			if dag == "job" {
				hrec(hist, proc, "ok", "send", dag, id+";o="+enc(id))
			}
			keep(dag, jr, id, "ack")
			event("dagu.enqueue_acked")
			if st == 409 {
				event("dagu.enqueue_acked_after_conflict")
			}
			return 0
		case st >= 400 && st < 500:
			if dag == "job" {
				hrec(hist, proc, "fail", "send", dag, id)
			}
			keep(dag, jr, id, "failed")
			fmt.Println("enqueue", dag, id, st, strings.TrimSpace(string(b)))
			return 1
		default:
			if uncertain && st == 500 {
				if rs, label, _ := status(dag, id); rs == 200 && label != "" {
					if dag == "job" {
						hrec(hist, proc, "ok", "send", dag, id+";o="+enc(id))
					}
					keep(dag, jr, id, "ack")
					event("dagu.enqueue_acked_after_conflict")
					fmt.Println("enqueue", dag, id, "500 on a retry; the run exists:", label)
					return 0
				}
			}
			uncertain = true
			fmt.Println("enqueue", dag, id, "try", i, st, err, strings.TrimSpace(string(b)))
		}
	}
	if dag == "job" {
		hrec(hist, proc, "info", "send", dag, id)
	}
	keep(dag, jr, id, "unknown")
	return 1
}

// keep records an outcome: a job run's in the journal and hydo's outcome files, a flaky run's only
// in its own journal (the flaky runs are not part of the history).
func keep(dag, jr, id, oc string) {
	if dag == "job" {
		record(jr, id, oc, id)
		return
	}
	appendSynced(jr, id+" "+oc+" "+id)
}

// status reads one run: the HTTP status, the run's status label and the raw answer's start.
func status(dag, id string) (int, string, string) {
	st, b, err := call("GET", "/api/v1/dag-runs/"+dag+"/"+id, nil)
	if err != nil {
		return 0, "", err.Error()
	}
	var r struct {
		DagRunDetails struct {
			StatusLabel string `json:"statusLabel"`
		} `json:"dagRunDetails"`
		StatusLabel string `json:"statusLabel"`
	}
	json.Unmarshal(b, &r)
	label := r.DagRunDetails.StatusLabel
	if label == "" {
		label = r.StatusLabel
	}
	raw := strings.TrimSpace(string(b))
	return st, label, raw[:min(300, len(raw))]
}

func terminal(label string) bool {
	switch label {
	case "succeeded", "failed", "aborted", "partially_succeeded", "rejected", "cancelled", "canceled":
		return true
	}
	return false
}

// effectCount counts the effect lines of one kind ("work" or "try") per ID.
func effectCount(kind string) map[string]int {
	n := map[string]int{}
	for _, l := range readLines(effects) {
		f := strings.Fields(l)
		if len(f) == 3 && f[2] == kind {
			n[f[0]]++
		}
	}
	return n
}

// waitEnded waits until every acknowledged id of a DAG has a final status, or until the labels
// stop changing for the quiet window; it returns the last labels.
func waitEnded(dag string, ids []string, deadline float64) map[string]string {
	labels := map[string]string{}
	last, lastKey := uptime(), ""
	for {
		var pending []string
		for _, id := range ids {
			if terminal(labels[id]) {
				continue
			}
			st, label, _ := status(dag, id)
			if st == 0 {
				label = "?"
			} else if st == 404 {
				label = "not-found"
			}
			labels[id] = label
			if !terminal(label) {
				pending = append(pending, id+"="+label)
			}
		}
		key := strings.Join(pending, ",")
		if key != lastKey {
			lastKey, last = key, uptime()
		}
		if len(pending) == 0 || uptime() >= deadline || uptime()-last >= 90 {
			if len(pending) > 0 {
				fmt.Println(dag, "not ended:", key)
			}
			return labels
		}
		time.Sleep(2 * time.Second)
	}
}

func acked(path string) []string {
	ids, oc, _ := outcomesOf(path)
	var out []string
	for _, id := range ids {
		if oc[id] == "ack" {
			out = append(out, id)
		}
	}
	return out
}

// outcomesOf reads a journal without $HYDO_OUTCOMES (the flaky runs have their own journal).
func outcomesOf(path string) ([]string, map[string]string, map[string]string) {
	if path == journal {
		return outcomes(path)
	}
	save := os.Getenv("HYDO_OUTCOMES")
	os.Setenv("HYDO_OUTCOMES", "")
	defer os.Setenv("HYDO_OUTCOMES", save)
	return outcomes(path)
}

func readback() int {
	ids, oc, _ := outcomes(journal)
	var ack []string
	for _, id := range ids {
		if oc[id] == "ack" || oc[id] == "unknown" {
			ack = append(ack, id)
		}
	}
	labels := waitEnded("job", ack, uptime()+240)
	fx := effectCount("work")
	const proc = 100001
	var inv, items []string
	for _, id := range ack {
		label := labels[id]
		item := id + ";o=" + enc(id)
		switch {
		case label == "?":
			continue // no answer: no read
		case label == "succeeded":
			item += ";s=ok"
		case terminal(label):
			item += ";s=fail;e=" + enc(label)
		default:
			item += ";s=info"
		}
		item += fmt.Sprintf(";f=%d", fx[id])
		inv = append(inv, id)
		items = append(items, item)
		if fx[id] > 1 || (label == "succeeded" && fx[id] == 0) || !terminal(label) {
			consoleLine(fmt.Sprintf("dgc: job run %s (%s) ended %s with %d effects", id, oc[id], label, fx[id]))
		}
	}
	for i := 0; i < len(inv); i += 20 {
		j := min(i+20, len(inv))
		hrec(hist, proc, "invoke", append([]string{"status", "job"}, inv[i:j]...)...)
		hrec(hist, proc, "ok", append([]string{"status", "job"}, items[i:j]...)...)
	}
	return 0
}

// retries: every acknowledged flaky run ends failed after at most 3 tries (limit 2).
func retries() int {
	ids := acked(jflaky)
	if len(ids) == 0 {
		fmt.Println("no acknowledged flaky run")
		return 0
	}
	labels := waitEnded("flaky", ids, uptime()+45)
	tries := effectCount("try")
	bad := 0
	sort.Strings(ids)
	for _, id := range ids {
		if tries[id] > 3 || labels[id] == "succeeded" {
			bad++
			fmt.Printf("flaky run %s: %d tries, status %s (retry_policy limit 2: at most 3 tries)\n", id, tries[id], labels[id])
		} else if !terminal(labels[id]) {
			bad++
			fmt.Printf("flaky run %s: %d tries, still %s 45 s into the check (its retry waits interval_sec 1)\n", id, tries[id], labels[id])
		}
	}
	fmt.Printf("%d acknowledged flaky runs, %d broke the retry limit\n", len(ids), bad)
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
