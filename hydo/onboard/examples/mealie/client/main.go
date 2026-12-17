// mlc is the test client of the Mealie example: the workload's recipes and shopping list items
// through Mealie's REST API, the read-back and the checks.
//
//	mlc ready               Mealie answers GET /api/app/about
//	mlc init                a sign-in as the default admin and the shopping list hydo
//	mlc op recipe           one recipe: a save, one or two edits of its description, and in
//	                        one command of four a delete (the composer's HYDO_* variables)
//	mlc op shop             one to three additions of one unit of an item to the shopping list
//	                        hydo, one at a time; the items are shared by all commands
//	mlc op pair             two additions of one unit of one shared item at the same moment
//	mlc readback            the final: of the messages check: each recipe write's effect
//	mlc check quantities    every item's quantity counts every acknowledged addition and
//	                        nothing that Mealie refused, and each item is one row
//	mlc check serves        Mealie saves a new recipe and shows it
//
// Mealie listens on 10.89.0.11:9000. Adding an item that the list already holds (the same food,
// or the same note without a food) merges it into that row: Mealie reads the list's items and
// writes the sum (mealie/services/household_services/shopping_lists.py, bulk_create_items).
//
// Keys and values. A recipe is the key c<n> (n is the command that saved it); its name is
// "hydo-<key>-<seed>" and its description "v<k> ...": k is the seq of the write that set it. The
// history w (a messages check) has one id per write, <letter>.<key>.<seq>.<value>:
//
//	save    p  POST /api/recipes, then PATCH of its description (value v<seq>)
//	edit    e  PATCH /api/recipes/<slug> (value v<seq>)
//	delete  x  DELETE /api/recipes/<slug> (value x)
//
// An addition to the list is a line "<item> <cmd>.<i> ack|failed|unknown" in the client's synced
// journal /data/mlc/adds; the item is the note "hydo-s<j>-<seed>", j from 0 to 2.
//
// Outcomes ($HYDO_ACKED, $HYDO_OUTCOMES "<id> ack|failed|unknown"): a 2xx acknowledges; a 4xx
// fails; every other answer, a timeout and no answer are unknown. A key whose write ended unknown
// takes no further writes.
package main

import (
	"fmt"
	"math"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"
)

const (
	base        = "http://10.89.0.11:9000"
	stateDir    = "/tmp/mlc"
	keyDir      = "/data/mlc"
	email       = "changeme@example.com" // Mealie's default admin (docs: "Default credentials")
	password    = "MyPassword"
	opKinds     = "pex"
	eventPrefix = "ml"
	items       = 3
)

func recipeName(key string) string { return fmt.Sprintf("hydo-%s-%d", key, seed()) }

func itemNote(j int) string { return fmt.Sprintf("hydo-s%d-%d", j, seed()) }

func tokenFile() string { return filepath.Join(stateDir, "token") }

func signIn() error {
	f := url.Values{}
	f.Set("username", email)
	f.Set("password", password)
	a := do("POST", "/api/auth/token", map[string]string{"Content-Type": "application/x-www-form-urlencoded"}, []byte(f.Encode()), 30*time.Second)
	t := str(a.obj(), "access_token")
	if a.err != nil || a.status != 200 || t == "" {
		return fmt.Errorf("sign-in: %v %s", a.err, a.text())
	}
	os.MkdirAll(stateDir, 0o755)
	return os.WriteFile(tokenFile(), []byte(t+"\n"), 0o644)
}

// call sends one request with the session; a 401 signs in again and sends it once more, because
// a 401 had no effect.
func call(method, path string, body any, timeout time.Duration) answer {
	for try := 0; try < 2; try++ {
		if readFirst(tokenFile()) == "" {
			if err := signIn(); err != nil {
				return answer{err: err}
			}
		}
		h := map[string]string{"Authorization": "Bearer " + readFirst(tokenFile())}
		var b []byte
		if body != nil {
			b = jsonBody(body)
			h["Content-Type"] = "application/json"
		}
		a := do(method, path, h, b, timeout)
		if a.status != 401 {
			return a
		}
		os.Remove(tokenFile())
	}
	return answer{status: 401, err: fmt.Errorf("401 after a new sign-in")}
}

func listID() string { return readFirst(filepath.Join(keyDir, "list")) }

// ---- the commands ----

func ready() int {
	a := do("GET", "/api/app/about", nil, nil, 5*time.Second)
	if a.err == nil && a.status == 200 {
		return 0
	}
	return 1
}

func initAll() int {
	os.MkdirAll(keyDir, 0o755)
	appendSynced(filepath.Join(keyDir, "seed"), os.Getenv("HYDO_SEED"))
	if err := signIn(); err != nil {
		fmt.Println("mlc: init:", err)
		return 1
	}
	a := call("POST", "/api/households/shopping/lists", map[string]any{"name": "hydo"}, 60*time.Second)
	id := str(a.obj(), "id")
	if a.err != nil || a.status/100 != 2 || id == "" {
		fmt.Println("mlc: init: shopping list:", a.err, a.text())
		return 1
	}
	writeSynced(filepath.Join(keyDir, "list"), id+"\n")
	fmt.Println("mlc: init: shopping list", id)
	return 0
}

func pause(r interface{ IntN(int) int }) {
	time.Sleep(time.Duration(200+r.IntN(800)) * time.Millisecond)
}

func describe(v string) map[string]any {
	return map[string]any{"description": v + " a recipe of hydo's test"}
}

// opRecipe: one recipe. The save (POST with its name, then a PATCH that sets the description
// v1; together the write p), one or two edits of the description, and in one command of four a
// delete. A write whose outcome is not certain ends the command.
func opRecipe() int {
	r := rng()
	key := "c" + strconv.Itoa(cmdID())
	seq := 1
	o := op{"p", key, seq, "v1"}
	begin(o)
	a := call("POST", "/api/recipes", map[string]any{"name": recipeName(key)}, 30*time.Second)
	oc, why := outcome(a)
	slug := strings.Trim(strings.TrimSpace(string(a.body)), "\"")
	if oc == "ack" && slug == "" {
		oc, why = "unknown", "no slug in the answer: "+a.text()
	}
	if oc == "ack" {
		p := call("PATCH", "/api/recipes/"+slug, describe("v1"), 30*time.Second)
		oc, why = outcome(p)
	}
	finish(o, oc, slug, why)
	if oc != "ack" {
		return 0
	}
	for i, n := 0, 1+r.IntN(2); i < n; i++ {
		pause(r)
		seq++
		v := "v" + strconv.Itoa(seq)
		o := op{"e", key, seq, v}
		begin(o)
		a := call("PATCH", "/api/recipes/"+slug, describe(v), 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, slug, why)
		if oc != "ack" {
			return 0
		}
	}
	if r.IntN(4) == 0 {
		pause(r)
		seq++
		o := op{"x", key, seq, "x"}
		begin(o)
		a := call("DELETE", "/api/recipes/"+slug, nil, 30*time.Second)
		oc, why := outcome(a)
		finish(o, oc, slug, why)
	}
	return 0
}

// opShop: one to three additions of one unit of one shared item, one at a time.
func opShop() int {
	r := rng()
	lid := listID()
	if lid == "" {
		fmt.Println("mlc: op shop: no list (init did not finish)")
		return 0
	}
	j := r.IntN(items)
	note := itemNote(j)
	journal := filepath.Join(keyDir, "adds")
	for i, n := 0, 1+r.IntN(3); i < n; i++ {
		if i > 0 {
			time.Sleep(time.Duration(r.IntN(300)) * time.Millisecond)
		}
		id := fmt.Sprintf("%d.%d", cmdID(), i)
		appendSynced(journal, note+" "+id+" unknown")
		a := call("POST", "/api/households/shopping/items", map[string]any{
			"shoppingListId": lid, "note": note, "quantity": 1, "isFood": false,
		}, 30*time.Second)
		oc, why := outcome(a)
		appendSynced(journal, note+" "+id+" "+oc)
		hrec("adds", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "add", note, id)
		if oc != "ack" {
			fmt.Fprintf(os.Stderr, "mlc: add %s %s: %s: %s\n", note, id, oc, why)
			return 0
		}
		event("ml.add_acked")
	}
	return 0
}

// opPair: two additions of one unit of one shared item at the same moment, as two members of a
// household add the same thing from two phones.
func opPair() int {
	r := rng()
	lid := listID()
	if lid == "" {
		fmt.Println("mlc: op pair: no list (init did not finish)")
		return 0
	}
	note := itemNote(r.IntN(items))
	journal := filepath.Join(keyDir, "adds")
	done := make(chan struct{}, 2)
	for i := 0; i < 2; i++ {
		id := fmt.Sprintf("%d.p%d", cmdID(), i)
		appendSynced(journal, note+" "+id+" unknown")
		go func(id string) {
			defer func() { done <- struct{}{} }()
			a := call("POST", "/api/households/shopping/items", map[string]any{
				"shoppingListId": lid, "note": note, "quantity": 1, "isFood": false,
			}, 30*time.Second)
			oc, why := outcome(a)
			appendSynced(journal, note+" "+id+" "+oc)
			hrec("adds", cmdID(), map[string]string{"ack": "ok", "failed": "fail", "unknown": "info"}[oc], "add", note, id)
			if oc != "ack" {
				fmt.Fprintf(os.Stderr, "mlc: add %s %s: %s: %s\n", note, id, oc, why)
			}
		}(id)
	}
	<-done
	<-done
	return 0
}

// ---- the read-back ----

func waitServing(until time.Time) bool {
	for {
		a := call("GET", "/api/households/shopping/lists?perPage=1", nil, 10*time.Second)
		if a.err == nil && a.status == 200 {
			return true
		}
		if time.Now().After(until) {
			return false
		}
		time.Sleep(3 * time.Second)
	}
}

// recipeVersion gives the version in a recipe's description, "x" when Mealie has none.
func recipeVersion(key string) (string, error) {
	a := call("GET", "/api/recipes/"+recipeName(key), nil, 30*time.Second)
	if a.err != nil {
		return "", a.err
	}
	if a.status == 404 {
		return "x", nil
	}
	if a.status != 200 {
		return "", fmt.Errorf("GET recipe %s: %s", key, a.text())
	}
	d := str(a.obj(), "description")
	return strings.Fields(d + " none")[0], nil
}

func readBack() int {
	by, oc := opsByKey()
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("no read-back: Mealie did not answer within 300 s of the heal")
		return 0
	}
	var keys []string
	for k := range by {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	var ids, items []string
	odd := 0
	for _, k := range keys {
		got, err := recipeVersion(k)
		if err != nil {
			fmt.Println("no read-back:", err)
			return 0
		}
		i, it, bad := judgeKey(k, by[k], oc, got, 1)
		ids, items = append(ids, i...), append(items, it...)
		if bad != "" {
			if odd++; odd <= 12 {
				fmt.Println(bad)
			}
		}
	}
	emitReadback(ids, items)
	fmt.Printf("read back %d writes of %d keys\n", len(items), len(keys))
	return 0
}

// ---- the checks ----

type row struct {
	id      string
	qty     float64
	checked bool
}

func listItems(lid string) (map[string][]row, error) {
	q := url.QueryEscape(fmt.Sprintf("shoppingListId=%s", lid))
	a := call("GET", "/api/households/shopping/items?perPage=-1&queryFilter="+q, nil, 60*time.Second)
	if a.err != nil || a.status != 200 {
		return nil, fmt.Errorf("GET items: %v %s", a.err, a.text())
	}
	out := map[string][]row{}
	its, _ := a.obj()["items"].([]any)
	for _, x := range its {
		m, _ := x.(map[string]any)
		q, _ := m["quantity"].(float64)
		c, _ := m["checked"].(bool)
		out[str(m, "note")] = append(out[str(m, "note")], row{str(m, "id"), q, c})
	}
	return out, nil
}

// checkQuantities: the quantity of each item (the sum of its rows) is at least the number of
// acknowledged additions and at most that plus the additions of unknown outcome, and each item
// is one row: an addition merges into the row that the list holds.
func checkQuantities() int {
	if !waitServing(time.Now().Add(300 * time.Second)) {
		fmt.Println("mlc: check quantities: Mealie did not answer within 300 s of the heal")
		return 1
	}
	lid := listID()
	if lid == "" {
		fmt.Println("mlc: check quantities: no list")
		return 0
	}
	last := map[string]string{}
	noteOf := map[string]string{}
	for _, l := range readLines(filepath.Join(keyDir, "adds")) {
		f := strings.Fields(l)
		if len(f) != 3 {
			continue
		}
		if f[2] == "unknown" && last[f[1]] != "" && last[f[1]] != "unknown" {
			continue
		}
		last[f[1]] = f[2]
		noteOf[f[1]] = f[0]
	}
	acked := map[string]int{}
	unknown := map[string]int{}
	for id, oc := range last {
		switch oc {
		case "ack":
			acked[noteOf[id]]++
		case "unknown":
			unknown[noteOf[id]]++
		}
	}
	rows, err := listItems(lid)
	if err != nil {
		fmt.Println("mlc: check quantities:", err)
		return 1
	}
	bad := 0
	for j := 0; j < items; j++ {
		n := itemNote(j)
		var sum float64
		for _, r := range rows[n] {
			sum += r.qty
		}
		lo, hi := float64(acked[n]), float64(acked[n]+unknown[n])
		if sum < lo-1e-9 || sum > hi+1e-9 || math.IsNaN(sum) {
			bad++
			fmt.Printf("mlc: check quantities: %s has quantity %g in %d rows; %d additions were acknowledged and %d unknown\n", n, sum, len(rows[n]), acked[n], unknown[n])
		}
		if len(rows[n]) > 1 {
			bad++
			fmt.Printf("mlc: check quantities: %s is %d rows (quantities", n, len(rows[n]))
			for _, r := range rows[n] {
				fmt.Printf(" %g", r.qty)
			}
			fmt.Println("), not merged into one")
		}
	}
	if bad > 0 {
		return 1
	}
	fmt.Printf("mlc: check quantities: %d items agree with their additions\n", items)
	return 0
}

func checkServes() int {
	name := fmt.Sprintf("serves-%d", time.Now().UnixNano()%1000000)
	a := call("POST", "/api/recipes", map[string]any{"name": name}, 20*time.Second)
	slug := strings.Trim(strings.TrimSpace(string(a.body)), "\"")
	if a.err != nil || a.status/100 != 2 || slug == "" {
		fmt.Println("mlc: check serves: save:", a.err, a.text())
		return 1
	}
	g := call("GET", "/api/recipes/"+slug, nil, 20*time.Second)
	if g.err != nil || g.status != 200 {
		fmt.Println("mlc: check serves: read:", g.err, g.text())
		return 1
	}
	call("DELETE", "/api/recipes/"+slug, nil, 20*time.Second)
	return 0
}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: mlc ready|init|op recipe|op shop|op pair|readback|check quantities|check serves")
		os.Exit(2)
	}
	arg := func(i int) string {
		if len(os.Args) > i {
			return os.Args[i]
		}
		return ""
	}
	rc := 2
	switch os.Args[1] {
	case "ready":
		rc = ready()
	case "init":
		rc = initAll()
	case "op":
		switch arg(2) {
		case "recipe":
			rc = opRecipe()
		case "shop":
			rc = opShop()
		case "pair":
			rc = opPair()
		}
	case "readback":
		rc = readBack()
	case "check":
		switch arg(2) {
		case "quantities":
			rc = checkQuantities()
		case "serves":
			rc = checkServes()
		}
	}
	os.Exit(rc)
}
