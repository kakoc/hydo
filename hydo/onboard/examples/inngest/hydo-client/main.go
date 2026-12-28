// igc: the test client of the Inngest example, for hydo's workload.
//
//	igc send <id>   send three events in one request to Inngest's event API (POST /e/<key>), each
//	                with a fixed event id: aa/run {k: r<id>} (id r<id>), aa/idem {key: i<id/2>}
//	                (id i<id>; two commands share one idempotency key), aa/lim {acct: a<id mod 2>,
//	                k: l<id>} (id l<id>). An unanswered request is sent again with the same ids,
//	                as the SDKs do; acknowledged on 200
//	igc check       the final check: every acknowledged event ran its function, no event ran its
//	                function in two runs, one idempotency key started at most one run, and no
//	                two runs of one account's step ran at once
//	igc sync        sync the app (an unsigned PUT to its serve URL makes it register itself), then
//	                send probe events aa/run (k: probe<n>)
//	                until one runs (up to 280 s)
//	igc ready       exit 0 when the API answers /health
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"sort"
	"strconv"
	"strings"
	"time"
)

var (
	api     = envDef("IGC_API", "http://inngest:8288")
	evKey   = envDef("IGC_EVENT_KEY", "hydoeventkey")
	dir     = envDef("IGC_DIR", "/data/igc")
	fx      = envDef("IGC_FX", "/data/vol/fx/effects")
	journal = dir + "/outcomes"
	httpc   = &http.Client{Timeout: 10 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: igc send <id> | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "send":
		os.Exit(send(os.Args[2]))
	case "check":
		os.Exit(check())
	case "sync":
		os.Exit(syncWait())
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

func events(id string) []map[string]any {
	n := atoiDef(id, 0)
	return []map[string]any{
		{"name": "aa/run", "id": "r" + id, "data": map[string]any{"k": "r" + id}},
		{"name": "aa/idem", "id": "i" + id, "data": map[string]any{"key": fmt.Sprintf("i%d", n/2)}},
		{"name": "aa/lim", "id": "l" + id, "data": map[string]any{"acct": fmt.Sprintf("a%d", n%2), "k": "l" + id}},
	}
}

func send(id string) int {
	body, _ := json.Marshal(events(id))
	var last string
	for try := 0; try < 3; try++ {
		r, err := httpc.Post(api+"/e/"+evKey, "application/json", bytes.NewReader(body))
		if err == nil {
			b, _ := io.ReadAll(r.Body)
			r.Body.Close()
			if r.StatusCode == 200 {
				record(journal, "e"+id, "ack", "")
				event("inngest.events_acked")
				return 0
			}
			last = fmt.Sprintf("%d %s", r.StatusCode, strings.TrimSpace(string(b)))
			if r.StatusCode >= 400 && r.StatusCode < 500 {
				record(journal, "e"+id, "failed", "")
				fmt.Println("send", id, last)
				return 1
			}
		} else {
			last = err.Error()
		}
		time.Sleep(time.Second)
	}
	record(journal, "e"+id, "unknown", "")
	fmt.Println("send", id, last)
	return 1
}

type fxLine struct {
	kind, a, run, b, boot string
	mono                  int64
}

func effects() []fxLine {
	var out []fxLine
	for _, l := range readLines(fx) {
		f := strings.Fields(l)
		if len(f) < 6 {
			continue
		}
		m, _ := strconv.ParseInt(f[5], 10, 64)
		out = append(out, fxLine{f[0], f[1], f[2], f[3], f[4], m})
	}
	return out
}

func check() int {
	ids, oc, _ := outcomes(journal)
	var acked []string
	nUnknown := 0
	for _, id := range ids {
		switch oc[id] {
		case "ack":
			acked = append(acked, strings.TrimPrefix(id, "e"))
		case "unknown":
			nUnknown++
		}
	}
	// wait until every acknowledged event ran its functions' steps (up to 300 s)
	end := time.Now().Add(300 * time.Second)
	var missing []string
	var fl []fxLine
	for {
		fl = effects()
		runK, idemK, limK := map[string]bool{}, map[string]bool{}, map[string]bool{}
		for _, l := range fl {
			switch l.kind {
			case "run":
				runK[l.a] = true
			case "idem":
				idemK[l.a] = true
			case "lim-end":
				limK[l.b] = true
			}
		}
		missing = missing[:0]
		for _, id := range acked {
			n := atoiDef(id, 0)
			if !runK["r"+id] {
				missing = append(missing, "aa/run r"+id)
			}
			if !idemK[fmt.Sprintf("i%d", n/2)] {
				missing = append(missing, fmt.Sprintf("aa/idem i%s (key i%d)", id, n/2))
			}
			if !limK["l"+id] {
				missing = append(missing, "aa/lim l"+id)
			}
		}
		if len(missing) == 0 || time.Now().After(end) {
			break
		}
		time.Sleep(3 * time.Second)
	}
	bad := 0
	if len(missing) > 0 {
		bad++
		fmt.Printf("acknowledged events whose function never ran its step in 300 s: %s\n", strings.Join(missing, ", "))
	}
	// one event, one run; one idempotency key, one run
	runs := map[string]map[string]bool{}
	for _, l := range fl {
		if l.kind == "run" || l.kind == "idem" {
			k := l.kind + " " + l.a
			if runs[k] == nil {
				runs[k] = map[string]bool{}
			}
			runs[k][l.run] = true
		}
	}
	var multi []string
	for k, rs := range runs {
		if len(rs) > 1 {
			multi = append(multi, fmt.Sprintf("%s (%d runs)", k, len(rs)))
		}
	}
	sort.Strings(multi)
	if len(multi) > 0 {
		bad++
		fmt.Printf("events or idempotency keys that started more than one run: %s\n", strings.Join(multi, ", "))
	}
	// the concurrency limit: one account's steps never overlap (within one boot)
	type iv struct {
		s, e int64
		run  string
	}
	open := map[string]fxLine{}
	ivs := map[string][]iv{}
	for _, l := range fl {
		key := l.a + " " + l.run + " " + l.boot
		switch l.kind {
		case "lim-start":
			open[key] = l
		case "lim-end":
			if s, ok := open[key]; ok {
				ivs[l.a+" "+l.boot] = append(ivs[l.a+" "+l.boot], iv{s.mono, l.mono, l.run})
				delete(open, key)
			}
		}
	}
	var over []string
	for k, xs := range ivs {
		for i := range xs {
			for j := i + 1; j < len(xs); j++ {
				if xs[i].run != xs[j].run && xs[i].s < xs[j].e && xs[j].s < xs[i].e {
					over = append(over, fmt.Sprintf("%s: %s and %s", strings.Fields(k)[0], xs[i].run, xs[j].run))
				}
			}
		}
	}
	sort.Strings(over)
	if len(over) > 0 {
		bad++
		fmt.Printf("steps of one account that ran at once (limit 1): %s\n", strings.Join(over[:min(10, len(over))], "; "))
	}
	fmt.Printf("%d acknowledged requests (%d unknown), %d effect lines, %d missing, %d keys with more than one run, %d overlaps\n",
		len(acked), nUnknown, len(fl), len(missing), len(multi), len(over))
	if bad > 0 {
		return 1
	}
	return 0
}

func syncWait() int {
	end := time.Now().Add(280 * time.Second)
	for n := 0; time.Now().Before(end); n++ {
		if req, err := http.NewRequest("PUT", envDef("IGC_APP", "http://app:3000/api/inngest"), nil); err == nil {
			if r, err := httpc.Do(req); err == nil {
				r.Body.Close()
			}
		}
		k := fmt.Sprintf("probe%d", n)
		body, _ := json.Marshal([]map[string]any{{"name": "aa/run", "id": k, "data": map[string]any{"k": k}}})
		if r, err := httpc.Post(api+"/e/"+evKey, "application/json", bytes.NewReader(body)); err == nil {
			r.Body.Close()
		}
		for i := 0; i < 5; i++ {
			time.Sleep(time.Second)
			for _, l := range effects() {
				if l.kind == "run" && strings.HasPrefix(l.a, "probe") {
					return 0
				}
			}
		}
	}
	fmt.Println("sync: no probe event ran in 280 s")
	return 1
}
