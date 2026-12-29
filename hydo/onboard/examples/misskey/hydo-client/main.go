// mkc: the test client of the Misskey example, for hydo's workload.
//
//	mkc init           wait for the server, create the admin (the first account) and $MKC_USERS
//	                   users (POST /api/admin/accounts/create), and keep their tokens
//	mkc vote <id> [k]  the admin posts a note with a single-choice poll (multiple: false); then k
//	                   users each send a vote for choice 0 and one for choice 1 at the same time
//	                   (POST /api/notes/polls/vote); every vote answered 204 is acknowledged
//	mkc vote <id> [k] serial  the same, but each user's two votes go one after the other
//	mkc check          the final check: no user has two acknowledged votes in one single-choice
//	                   poll, and each poll's counts (POST /api/notes/show) sum to at most its voters
//	mkc ready          exit 0 when the server answers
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
	api     = envDef("MKC_API", "http://web:3000/api")
	dir     = envDef("MKC_DIR", "/data/mkc")
	nUsers  = atoiDef(os.Getenv("MKC_USERS"), 8)
	burst   = atoiDef(os.Getenv("MKC_BURST"), 4)
	journal = dir + "/outcomes"
	stateF  = dir + "/state.json"
	httpc   = &http.Client{Timeout: 30 * time.Second}
)

const pass = "Passw0rd123"

type state struct {
	Admin string   `json:"admin"`
	Users []string `json:"users"`
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: mkc init | vote <id> [k] | check | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initUsers())
	case "vote":
		k := burst
		if len(os.Args) > 3 {
			k = atoiDef(os.Args[3], burst)
		}
		os.Exit(vote(os.Args[2], k, len(os.Args) > 4 && os.Args[4] == "serial"))
	case "check":
		os.Exit(check())
	case "ready":
		st, _, err := post("meta", map[string]any{})
		if err != nil || st != 200 {
			fmt.Println("not ready", st, err)
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

func post(path string, body any) (int, []byte, error) {
	b, _ := json.Marshal(body)
	r, err := httpc.Post(api+"/"+path, "application/json", bytes.NewReader(b))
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

// account creates an account (the admin when token is empty) and returns its token; when the
// account exists already (an init that ran before a power cut), it signs in.
func account(admin, name string) string {
	for i := 0; i < 40; i++ {
		body := map[string]string{"username": name, "password": pass}
		if admin != "" {
			body["i"] = admin
		}
		var m struct {
			Token string `json:"token"`
			I     string `json:"i"`
		}
		st, b, err := post("admin/accounts/create", body)
		json.Unmarshal(b, &m)
		if st == 200 && m.Token != "" {
			return m.Token
		}
		st2, b2, _ := post("signin-flow", map[string]string{"username": name, "password": pass})
		json.Unmarshal(b2, &m)
		if st2 == 200 && m.I != "" {
			return m.I
		}
		fmt.Println("init: account", name, st, err, short(b), "signin", st2, short(b2))
		time.Sleep(5 * time.Second)
	}
	return ""
}

func initUsers() int {
	if _, ok := loadState(); ok {
		return 0
	}
	var s state
	if s.Admin = account("", "admin"); s.Admin == "" {
		return 1
	}
	for i := 1; i <= nUsers; i++ {
		t := account(s.Admin, fmt.Sprintf("u%d", i))
		if t == "" {
			return 1
		}
		s.Users = append(s.Users, t)
	}
	b, _ := json.Marshal(s)
	appendSynced(stateF, string(b))
	return 0
}

func loadState() (state, bool) {
	var s state
	l := readLines(stateF)
	if len(l) == 0 || json.Unmarshal([]byte(l[0]), &s) != nil || len(s.Users) == 0 {
		return s, false
	}
	return s, true
}

func vote(id string, k int, serial bool) int {
	s, ok := loadState()
	if !ok {
		fmt.Println("no state")
		return 1
	}
	st, b, err := post("notes/create", map[string]any{"i": s.Admin, "text": "poll " + id,
		"poll": map[string]any{"choices": []string{"yes", "no", "maybe"}, "multiple": false}})
	var m struct {
		CreatedNote struct {
			ID string `json:"id"`
		} `json:"createdNote"`
	}
	json.Unmarshal(b, &m)
	if st != 200 || m.CreatedNote.ID == "" {
		fmt.Println("poll", st, err, short(b))
		return 0
	}
	note := m.CreatedNote.ID
	appendSynced(dir+"/polls", note)
	k = min(k, len(s.Users))
	var wg sync.WaitGroup
	gate := make(chan struct{})
	res := make([]string, 2*k)
	for u := 0; u < k; u++ {
		var prev chan struct{}
		for c := 0; c < 2; c++ {
			wg.Add(1)
			done := make(chan struct{})
			go func(u, c int, after, done chan struct{}) {
				defer wg.Done()
				defer close(done)
				<-gate
				if after != nil {
					<-after
				}
				key := fmt.Sprintf("v%s.u%d.c%d", id, u+1, c)
				st, body, err := post("notes/polls/vote", map[string]any{"i": s.Users[u], "noteId": note, "choice": c})
				switch {
				case st == 204:
					record(journal, key, "ack", note)
					event("misskey.vote_acked")
				case st >= 400 && st < 500:
					record(journal, key, "failed", note)
				default:
					record(journal, key, "unknown", note)
					res[2*u+c] = fmt.Sprintf("%s %d %v %s", key, st, err, short(body))
				}
			}(u, c, prev, done)
			if serial {
				prev = done
			}
		}
	}
	close(gate)
	wg.Wait()
	for _, r := range res {
		if r != "" {
			fmt.Println("vote", r)
		}
	}
	return 0
}

func check() int {
	s, ok := loadState()
	if !ok {
		fmt.Println("no state: init did not finish")
		return 0
	}
	ids, oc, sid := outcomes(journal)
	acks := map[string]int{}   // poll id and user -> acknowledged votes
	voters := map[string]int{} // poll note -> users with an acknowledged or unknown vote
	seen := map[string]bool{}
	for _, id := range ids {
		if oc[id] == "failed" {
			continue
		}
		pu := id[:strings.LastIndex(id, ".c")]
		if oc[id] == "ack" {
			acks[pu]++
		}
		if !seen[pu] {
			seen[pu] = true
			voters[sid[id]]++
		}
	}
	var twice []string
	for pu, n := range acks {
		if n > 1 {
			twice = append(twice, pu)
		}
	}
	sort.Strings(twice)
	var over []string
	for _, note := range readLines(dir + "/polls") {
		st, b, err := post("notes/show", map[string]any{"i": s.Admin, "noteId": note})
		var m struct {
			Poll struct {
				Choices []struct {
					Votes int `json:"votes"`
				} `json:"choices"`
			} `json:"poll"`
		}
		if json.Unmarshal(b, &m) != nil || st != 200 {
			fmt.Println("check: note", note, st, err, short(b))
			continue
		}
		sum := 0
		for _, c := range m.Poll.Choices {
			sum += c.Votes
		}
		if sum > voters[note] {
			over = append(over, fmt.Sprintf("%s: %d votes from %d users", note, sum, voters[note]))
		}
	}
	fmt.Printf("%d polls, %d user votes acknowledged twice, %d polls with more votes than voters\n", len(readLines(dir+"/polls")), len(twice), len(over))
	rc := 0
	if len(twice) > 0 {
		fmt.Printf("a single-choice poll acknowledged two votes of one user: %s\n", strings.Join(twice, ", "))
		rc = 1
	}
	if len(over) > 0 {
		fmt.Printf("a single-choice poll counts more votes than voters: %s\n", strings.Join(over, "; "))
		rc = 1
	}
	return rc
}
