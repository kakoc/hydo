// inc: the test client of the Indico example, for hydo's workload.
//
//	inc register <id> [n]  n guests register at once for one registration form of the meeting
//	                       (form <id> modulo the number of forms in $INC_DIR/forms.json, which
//	                       workload/first_inc_setup writes): each guest opens the form (a session
//	                       and its CSRF token), then all n send the form (POST
//	                       /event/<event>/registrations/<form>/); an answer 200 is acknowledged
//	inc register <id> [n] serial  the same, but the guests send the form one after the other
//	inc check              the final check: no form holds more registrations than its limit
//	                       (read from $INC_DIR/counts, which checks/final_limits writes from
//	                       PostgreSQL), and no form acknowledged more registrations than its limit
//	inc setup-b64          print setup.py (the meeting and its forms) in base64
//	inc ready              exit 0 when Indico answers
package main

import (
	"bytes"
	_ "embed"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/http/cookiejar"
	"os"
	"regexp"
	"sort"
	"strings"
	"sync"
	"time"
)

var (
	base    = envDef("INC_URL", "http://indico:59999")
	dir     = envDef("INC_DIR", "/data/inc")
	limit   = atoiDef(os.Getenv("INC_LIMIT"), 3)
	burst   = atoiDef(os.Getenv("INC_BURST"), 6)
	journal = dir + "/outcomes"
	csrfRe  = regexp.MustCompile(`id="csrf-token"[^>]*content="([^"]*)"|name="csrf-token"[^>]*content="([^"]*)"`)
)

//go:embed setup.py
var setupPy []byte

type forms struct {
	Event    int   `json:"event"`
	Regforms []int `json:"regforms"`
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: inc register <id> [n] | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "register":
		n := burst
		if len(os.Args) > 3 {
			n = atoiDef(os.Args[3], burst)
		}
		os.Exit(register(os.Args[2], n, len(os.Args) > 4 && os.Args[4] == "serial"))
	case "check":
		os.Exit(check())
	case "setup-b64":
		// the setup script (setup.py, a copy of native/setup.py), for hydo-oci without a shared file
		fmt.Println(base64.StdEncoding.EncodeToString(setupPy))
	case "ready":
		c := &http.Client{Timeout: 10 * time.Second, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
		r, err := c.Get(base + "/")
		if err != nil || r.StatusCode >= 500 {
			fmt.Println("not ready", err)
			os.Exit(1)
		}
		r.Body.Close()
	default:
		os.Exit(2)
	}
}

func short(b []byte) string {
	s := strings.TrimSpace(string(b))
	return s[:min(300, len(s))]
}

func loadForms() (forms, bool) {
	var f forms
	for _, l := range readLines(dir + "/forms.json") {
		if json.Unmarshal([]byte(l), &f) == nil && len(f.Regforms) > 0 {
			return f, true
		}
	}
	return f, false
}

func register(id string, n int, serial bool) int {
	f, ok := loadForms()
	if !ok {
		fmt.Println("no forms")
		return 1
	}
	form := f.Regforms[atoiDef(id, 0)%len(f.Regforms)]
	url := fmt.Sprintf("%s/event/%d/registrations/%d/", base, f.Event, form)
	type guest struct {
		key, token string
		c          *http.Client
	}
	var gs []guest
	for k := 1; k <= n; k++ {
		jar, _ := cookiejar.New(nil)
		c := &http.Client{Timeout: 60 * time.Second, Jar: jar}
		key := fmt.Sprintf("r%s.%d", id, k)
		r, err := c.Get(url)
		if err != nil {
			fmt.Println("open", key, err)
			continue
		}
		page, _ := io.ReadAll(r.Body)
		r.Body.Close()
		m := csrfRe.FindSubmatch(page)
		if r.StatusCode != 200 || m == nil {
			fmt.Println("open", key, r.StatusCode, short(page))
			continue
		}
		tok := string(m[1]) + string(m[2])
		gs = append(gs, guest{key, tok, c})
	}
	var wg sync.WaitGroup
	gate := make(chan struct{})
	res := make([]string, len(gs))
	var prev chan struct{}
	for i, g := range gs {
		wg.Add(1)
		done := make(chan struct{})
		go func(i int, g guest, after, done chan struct{}) {
			defer wg.Done()
			defer close(done)
			body, _ := json.Marshal(map[string]string{"email": strings.ReplaceAll(g.key, ".", "-") + "@example.com",
				"first_name": "Guest", "last_name": g.key, "affiliation": ""})
			req, _ := http.NewRequest("POST", url, bytes.NewReader(body))
			req.Header.Set("Content-Type", "application/json")
			req.Header.Set("X-CSRF-Token", g.token)
			<-gate
			if after != nil {
				<-after
			}
			r, err := g.c.Do(req)
			st := 0
			var rb []byte
			if err == nil {
				st = r.StatusCode
				rb, _ = io.ReadAll(r.Body)
				r.Body.Close()
			}
			sys := fmt.Sprint(form)
			switch {
			case st == 200 && strings.Contains(string(rb), "redirect"):
				record(journal, g.key, "ack", sys)
				event("indico.registration_acked")
			case st >= 400 && st < 500:
				record(journal, g.key, "failed", sys)
			default:
				record(journal, g.key, "unknown", sys)
				res[i] = fmt.Sprintf("%s %d %v %s", g.key, st, err, short(rb))
			}
		}(i, g, prev, done)
		if serial {
			prev = done
		}
	}
	close(gate)
	wg.Wait()
	for _, r := range res {
		if r != "" {
			fmt.Println("register", r)
		}
	}
	return 0
}

func check() int {
	ids, oc, sid := outcomes(journal)
	acked := map[string]int{}
	for _, id := range ids {
		if oc[id] == "ack" {
			acked[sid[id]]++
		}
	}
	stored := map[string]int{}
	for _, l := range readLines(dir + "/counts") {
		var form string
		var n int
		if _, err := fmt.Sscanf(strings.ReplaceAll(l, "|", " "), "%s %d", &form, &n); err == nil {
			stored[form] = n
		}
	}
	var over []string
	keys := map[string]bool{}
	for k := range acked {
		keys[k] = true
	}
	for k := range stored {
		keys[k] = true
	}
	var forms []string
	for k := range keys {
		forms = append(forms, k)
	}
	sort.Strings(forms)
	for _, k := range forms {
		if stored[k] > limit || acked[k] > limit {
			over = append(over, fmt.Sprintf("form %s: %d registrations stored, %d acknowledged", k, stored[k], acked[k]))
		}
	}
	fmt.Printf("%d forms with registrations, limit %d each; %d over the limit\n", len(forms), limit, len(over))
	if len(over) > 0 {
		fmt.Printf("a registration form took more registrations than its limit: %s\n", strings.Join(over, "; "))
		return 1
	}
	return 0
}
