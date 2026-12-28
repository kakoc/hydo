// bgc: the test client of the pg-boss example, for hydo's workload.
//
//	bgc send <id>   send one job with the fixed id 00000000-0000-4000-8000-<id, 12 digits> through
//	                the API (POST /send); an unanswered request is sent again with the same id.
//	                Acknowledged when the API answers 200 with the id (or null with the job
//	                stored: a repeated id)
//	bgc check       the final check: every acknowledged job completes, and every completed job has
//	                exactly one effect row
//	bgc ready       exit 0 when the API answers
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
	api     = envDef("BGC_API", "http://api:3000")
	dir     = envDef("BGC_DIR", "/data/bgc")
	journal = dir + "/outcomes"
	httpc   = &http.Client{Timeout: 10 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: bgc send <id> | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "send":
		os.Exit(send(os.Args[2]))
	case "check":
		os.Exit(check())
	case "ready":
		r, err := httpc.Get(api + "/health")
		if err != nil || r.StatusCode != 200 {
			fmt.Println("not ready", err)
			os.Exit(1)
		}
		r.Body.Close()
	default:
		os.Exit(2)
	}
}

func jobID(id string) string {
	return fmt.Sprintf("00000000-0000-4000-8000-%012d", atoiDef(id, 0))
}

type state struct {
	Jobs []struct {
		ID    string `json:"id"`
		State string `json:"state"`
		Retry int    `json:"retry_count"`
	} `json:"jobs"`
	Fx []struct {
		JobID string `json:"job_id"`
		Rows  int    `json:"rows"`
	} `json:"fx"`
}

func getState(ids []string) (*state, error) {
	body, _ := json.Marshal(ids)
	r, err := httpc.Post(api+"/state", "application/json", bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	defer r.Body.Close()
	b, _ := io.ReadAll(r.Body)
	if r.StatusCode != 200 {
		return nil, fmt.Errorf("%d %s", r.StatusCode, strings.TrimSpace(string(b)))
	}
	var s state
	if err := json.Unmarshal(b, &s); err != nil {
		return nil, err
	}
	return &s, nil
}

func send(id string) int {
	jid := jobID(id)
	var last string
	for try := 0; try < 3; try++ {
		r, err := httpc.Post(api+"/send?id="+jid+"&n="+id, "application/json", nil)
		if err == nil {
			b, _ := io.ReadAll(r.Body)
			r.Body.Close()
			var m struct {
				ID *string `json:"id"`
			}
			json.Unmarshal(b, &m)
			if r.StatusCode == 200 && m.ID != nil && *m.ID == jid {
				record(journal, "j"+id, "ack", jid)
				event("pgboss.job_acked")
				return 0
			}
			if r.StatusCode == 200 {
				// null: the id is taken; acknowledged when the job is stored (an earlier try of this command)
				if s, err := getState([]string{jid}); err == nil && len(s.Jobs) == 1 {
					record(journal, "j"+id, "ack", jid)
					event("pgboss.job_acked")
					return 0
				}
			}
			last = fmt.Sprintf("%d %s", r.StatusCode, strings.TrimSpace(string(b)))
		} else {
			last = err.Error()
		}
		time.Sleep(time.Second)
	}
	record(journal, "j"+id, "unknown", jid)
	fmt.Println("send", id, last)
	return 1
}

func check() int {
	ids, oc, sid := outcomes(journal)
	var acked []string
	all := map[string]string{} // job id -> command id, of every command (acknowledged or not)
	nUnknown := 0
	for _, id := range ids {
		if sid[id] == "" {
			continue // a journal line without a job id (a damaged journal)
		}
		all[sid[id]] = id
		switch oc[id] {
		case "ack":
			acked = append(acked, sid[id])
		case "unknown":
			nUnknown++
		}
	}
	var every []string
	for j := range all {
		every = append(every, j)
	}
	sort.Strings(every)
	end := time.Now().Add(300 * time.Second)
	var s *state
	var err error
	for {
		s, err = getState(every)
		if err == nil {
			done := 0
			st := map[string]string{}
			for _, j := range s.Jobs {
				st[j.ID] = j.State
			}
			for _, j := range acked {
				if st[j] == "completed" || st[j] == "failed" || st[j] == "cancelled" {
					done++
				}
			}
			if done == len(acked) {
				break
			}
		}
		if time.Now().After(end) {
			break
		}
		time.Sleep(3 * time.Second)
	}
	if s == nil {
		fmt.Println("check: the API did not answer:", err)
		return 2
	}
	st, rt := map[string]string{}, map[string]int{}
	for _, j := range s.Jobs {
		st[j.ID], rt[j.ID] = j.State, j.Retry
	}
	rows := map[string]int{}
	for _, f := range s.Fx {
		rows[f.JobID] = f.Rows
	}
	bad := 0
	var lost, open, noFx, twice, notDone []string
	for _, j := range acked {
		switch {
		case st[j] == "":
			lost = append(lost, all[j])
		case st[j] == "completed" && rows[j] == 0:
			noFx = append(noFx, all[j])
		case st[j] != "completed" && st[j] != "failed" && st[j] != "cancelled":
			open = append(open, fmt.Sprintf("%s:%s(retry %d)", all[j], st[j], rt[j]))
		case st[j] != "completed":
			notDone = append(notDone, fmt.Sprintf("%s:%s", all[j], st[j]))
		}
	}
	for j, n := range rows {
		if n > 1 {
			twice = append(twice, fmt.Sprintf("%s (%d rows, %s, retry %d)", all[j], n, st[j], rt[j]))
		}
		if n >= 1 && st[j] != "completed" && st[j] != "" {
			// an effect row committed without the completion
			twice = append(twice, fmt.Sprintf("%s (%d rows but %s)", all[j], n, st[j]))
		}
	}
	sort.Strings(twice)
	if len(lost) > 0 {
		bad++
		fmt.Printf("acknowledged jobs that pg-boss does not have: %s\n", strings.Join(lost, ", "))
	}
	if len(open) > 0 {
		bad++
		fmt.Printf("acknowledged jobs not finished in 300 s: %s\n", strings.Join(open, ", "))
	}
	if len(noFx) > 0 {
		bad++
		fmt.Printf("completed jobs without their effect row: %s\n", strings.Join(noFx, ", "))
	}
	if len(twice) > 0 {
		bad++
		fmt.Printf("jobs whose effect rows do not match one completion: %s\n", strings.Join(twice, ", "))
	}
	fmt.Printf("%d acknowledged jobs (%d unknown), %d lost, %d not finished, %d failed or cancelled (%s), %d completed without effect, %d with wrong effect rows\n",
		len(acked), nUnknown, len(lost), len(open), len(notDone), strings.Join(notDone, " "), len(noFx), len(twice))
	if bad > 0 {
		return 1
	}
	return 0
}
