// ofc: the test client of the OpnForm example, for hydo's workload.
//
//	ofc init            wait for the API, register the admin (POST /register, the first user of a
//	                    self-hosted instance), and create two public forms with one text field:
//	                    LIM with a limit of $OFC_LIMIT submissions (max_submissions_count) and DUR
//	                    without a limit
//	ofc submit <id> [n] [dur]  n respondents answer LIM at once, and n/2 answer DUR at once (with
//	                    dur: n answer DUR and none LIM); each answer
//	                    that OpnForm accepts with 200 ("Form submission saved.") is acknowledged
//	ofc check           the final check, after waiting for the queue: LIM holds no more submissions
//	                    than its limit, and every acknowledged answer of DUR is stored
//	ofc ready           exit 0 when the API answers
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"os"
	"strings"
	"sync"
	"time"
)

var (
	api     = envDef("OFC_API", "http://ingress/api")
	dir     = envDef("OFC_DIR", "/data/ofc")
	limit   = atoiDef(os.Getenv("OFC_LIMIT"), 10)
	burst   = atoiDef(os.Getenv("OFC_BURST"), 4)
	wait    = atoiDef(os.Getenv("OFC_WAIT"), 90)
	journal = dir + "/outcomes"
	stateF  = dir + "/state.json"
	httpc   = &http.Client{Timeout: 30 * time.Second}
)

const (
	email = "admin@hydo.dev"
	pass  = "Passw0rd-1"
	field = "11111111-2222-4333-8444-555555555555"
)

type state struct {
	LimID   int    `json:"lim_id"`
	LimSlug string `json:"lim_slug"`
	DurID   int    `json:"dur_id"`
	DurSlug string `json:"dur_slug"`
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: ofc init | submit <id> [n] | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initForms())
	case "submit":
		n := burst
		if len(os.Args) > 3 {
			n = atoiDef(os.Args[3], burst)
		}
		os.Exit(submit(os.Args[2], n, len(os.Args) > 4 && os.Args[4] == "dur"))
	case "check":
		os.Exit(check())
	case "ready":
		st, _, err := call("GET", "/forms/none", "", nil)
		if err != nil || st != 404 {
			fmt.Println("not ready", st, err)
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

func call(method, path, token string, body any) (int, []byte, error) {
	var rd io.Reader
	if body != nil {
		b, _ := json.Marshal(body)
		rd = bytes.NewReader(b)
	}
	req, _ := http.NewRequest(method, api+path, rd)
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("Accept", "application/json")
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	r, err := httpc.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer r.Body.Close()
	out, _ := io.ReadAll(r.Body)
	return r.StatusCode, out, nil
}

func short(b []byte) string {
	s := strings.TrimSpace(string(b))
	return s[:min(300, len(s))]
}

// login takes a token: register (the first user) or log in.
func login() string {
	end := time.Now().Add(240 * time.Second)
	for time.Now().Before(end) {
		var m struct {
			Token string `json:"token"`
		}
		st, b, err := call("POST", "/login", "", map[string]string{"email": email, "password": pass})
		json.Unmarshal(b, &m)
		if st == 200 && m.Token != "" {
			return m.Token
		}
		st2, b2, err2 := call("POST", "/register", "", map[string]string{"name": "Admin", "email": email,
			"password": pass, "password_confirmation": pass, "hear_about_us": "other"})
		json.Unmarshal(b2, &m)
		if st2 == 200 && m.Token != "" {
			return m.Token
		}
		fmt.Println("login", st, err, short(b), "register", st2, err2, short(b2))
		time.Sleep(5 * time.Second)
	}
	return ""
}

func mkForm(token string, ws int, title string, lim int) (int, string) {
	f := map[string]any{"workspace_id": ws, "title": title, "visibility": "public", "language": "en",
		"theme": "default", "presentation_style": "classic", "width": "centered", "size": "md",
		"border_radius": "small", "dark_mode": "light", "color": "#3B82F6", "uppercase_labels": false,
		"no_branding": false, "transparent_background": false,
		"properties": []map[string]any{{"id": field, "name": "Name", "type": "text", "required": false}}}
	if lim > 0 {
		f["max_submissions_count"] = lim
	}
	for i := 0; i < 10; i++ {
		st, b, err := call("POST", "/open/forms", token, f)
		var m struct {
			Form struct {
				ID   int    `json:"id"`
				Slug string `json:"slug"`
			} `json:"form"`
		}
		json.Unmarshal(b, &m)
		if (st == 200 || st == 201) && m.Form.Slug != "" {
			return m.Form.ID, m.Form.Slug
		}
		fmt.Println("init: form", title, st, err, short(b))
		time.Sleep(3 * time.Second)
	}
	return 0, ""
}

func initForms() int {
	if b, err := os.ReadFile(stateF); err == nil && len(b) > 0 {
		return 0
	}
	token := login()
	if token == "" {
		return 1
	}
	st, b, err := call("GET", "/open/workspaces", token, nil)
	var wss []struct {
		ID int `json:"id"`
	}
	json.Unmarshal(b, &wss)
	if st != 200 || len(wss) == 0 {
		fmt.Println("init: workspaces", st, err, short(b))
		return 1
	}
	var s state
	s.LimID, s.LimSlug = mkForm(token, wss[0].ID, "LIM", limit)
	s.DurID, s.DurSlug = mkForm(token, wss[0].ID, "DUR", 0)
	if s.LimSlug == "" || s.DurSlug == "" {
		return 1
	}
	b, _ = json.Marshal(s)
	appendSynced(stateF, string(b))
	return 0
}

func loadState() (state, bool) {
	var s state
	l := readLines(stateF)
	if len(l) == 0 || json.Unmarshal([]byte(l[0]), &s) != nil {
		return s, false
	}
	return s, true
}

func submit(id string, n int, durOnly bool) int {
	s, ok := loadState()
	if !ok {
		fmt.Println("no state")
		return 1
	}
	type job struct{ key, slug string }
	var js []job
	nDur := max(1, n/2)
	if durOnly {
		nDur = n
	} else {
		for k := 1; k <= n; k++ {
			js = append(js, job{fmt.Sprintf("l%s.%d", id, k), s.LimSlug})
		}
	}
	for k := 1; k <= nDur; k++ {
		js = append(js, job{fmt.Sprintf("d%s.%d", id, k), s.DurSlug})
	}
	var wg sync.WaitGroup
	gate := make(chan struct{})
	res := make([]string, len(js))
	for i, j := range js {
		wg.Add(1)
		go func(i int, j job) {
			defer wg.Done()
			<-gate
			st, body, err := call("POST", "/forms/"+j.slug+"/answer", "", map[string]string{field: "respondent " + j.key})
			switch {
			case st == 200 && strings.Contains(string(body), "saved"):
				record(journal, j.key, "ack", "")
				event("opnform.answer_acked")
			case st >= 400 && st < 500:
				record(journal, j.key, "failed", "")
				res[i] = fmt.Sprintf("%s %d %s", j.key, st, short(body))
			default:
				record(journal, j.key, "unknown", "")
				res[i] = fmt.Sprintf("%s %d %v %s", j.key, st, err, short(body))
			}
		}(i, j)
	}
	close(gate)
	wg.Wait()
	for _, r := range res {
		if r != "" {
			fmt.Println("answer", r)
		}
	}
	return 0
}

// stored lists a form's stored submissions: their count and the page text (it holds the answers).
func stored(token string, id int) (int, string, error) {
	var all strings.Builder
	total := 0
	for page := 1; page < 50; page++ {
		st, b, err := call("GET", fmt.Sprintf("/open/forms/%d/submissions?per_page=100&page=%d", id, page), token, nil)
		if err != nil || st != 200 {
			return 0, "", fmt.Errorf("submissions %d %v %s", st, err, short(b))
		}
		var m struct {
			Data []json.RawMessage `json:"data"`
			Meta struct {
				Total    int `json:"total"`
				LastPage int `json:"last_page"`
			} `json:"meta"`
		}
		json.Unmarshal(b, &m)
		total = m.Meta.Total
		all.Write(b)
		if page >= m.Meta.LastPage || len(m.Data) == 0 {
			break
		}
	}
	return total, all.String(), nil
}

func check() int {
	s, ok := loadState()
	if !ok {
		fmt.Println("no state: init did not finish")
		return 0
	}
	ids, oc, _ := outcomes(journal)
	var limAcked, durAcked []string
	unknown := 0
	for _, id := range ids {
		switch oc[id] {
		case "ack":
			if strings.HasPrefix(id, "l") {
				limAcked = append(limAcked, id)
			} else {
				durAcked = append(durAcked, id)
			}
		case "unknown":
			unknown++
		}
	}
	token := login()
	if token == "" {
		fmt.Println("check: no token")
		return 2
	}
	// The answers are stored by the queue worker: wait until every acknowledged DUR answer is
	// stored, or OFC_WAIT seconds (less than hydo's 120 s for a check).
	end := time.Now().Add(time.Duration(wait) * time.Second)
	var missing []string
	var nLim int
	for {
		nl, _, err1 := stored(token, s.LimID)
		_, durText, err2 := stored(token, s.DurID)
		if err1 != nil || err2 != nil {
			fmt.Println("check:", err1, err2)
			if time.Now().After(end) {
				return 2
			}
			time.Sleep(5 * time.Second)
			continue
		}
		nLim = nl
		missing = missing[:0]
		for _, k := range durAcked {
			if !strings.Contains(durText, "respondent "+k+"\"") {
				missing = append(missing, k)
			}
		}
		if len(missing) == 0 || time.Now().After(end) {
			break
		}
		time.Sleep(5 * time.Second)
	}
	fmt.Printf("LIM: %d answers acknowledged, %d stored, limit %d; DUR: %d acknowledged, %d not stored after %d s; %d unknown\n",
		len(limAcked), nLim, limit, len(durAcked), len(missing), wait, unknown)
	rc := 0
	if nLim > limit {
		fmt.Printf("the form took more submissions than its limit: %d stored for a limit of %d\n", nLim, limit)
		rc = 1
	}
	if len(missing) > 0 {
		fmt.Printf("answers acknowledged as saved were never stored: %s\n", strings.Join(missing, ", "))
		rc = 1
	}
	return rc
}
