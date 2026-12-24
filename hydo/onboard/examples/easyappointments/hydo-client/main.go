// eac: the test client of the Easy!Appointments example, for hydo's workload. Customers book
// slots of the one provider through the public booking page's request (POST booking/register),
// and the admin's REST API (api/v1, basic authentication) reads the appointments back.
//
//	eac init            the web installation (installation/perform), then a check of the API
//	eac book <id>       one booking of a slot that the id's seed picks; recorded in the history "w"
//	eac readback        the messages check's final: every acknowledged booking is an appointment
//	eac check slots     the final_ check: no slot of the provider holds two appointments
//	eac ready           exit 0 when the booking page answers
package main

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"sort"
	"strconv"
	"strings"
	"time"
)

var (
	base    = envDef("EAC_BASE", "http://easyappointments:80/index.php")
	journal = envDef("EAC_DIR", "/data/eac") + "/outcomes"
)

const (
	admin    = "hydoadmin"
	adminPw  = "Hydo-admin-pass-1"
	hist     = "w"
	provider = 2 // the provider that the installation makes (Jane Doe), with the service 1
	service  = 1
	day      = "2026-12-28" // a Monday: the company's working plan has 09:00 to 18:00
)

// slots are the start times that the bookings pick from: few, so that customers meet.
var slots = []string{"09:00", "10:00", "11:00"}

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: eac init | book <id> | readback | check slots | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "init":
		os.Exit(initApp())
	case "book":
		os.Exit(book(os.Args[2]))
	case "readback":
		os.Exit(readback())
	case "check":
		os.Exit(checkSlots())
	case "ready":
		c := http.Client{Timeout: 3 * time.Second}
		r, err := c.Get(base + "/")
		if err != nil {
			os.Exit(1)
		}
		r.Body.Close()
		if r.StatusCode >= 500 {
			os.Exit(1)
		}
	default:
		os.Exit(2)
	}
}

type answer struct {
	code int
	body []byte
}

func do(method, path, ctype string, body []byte, auth bool, cookie string, timeout time.Duration) (answer, error) {
	req, err := http.NewRequest(method, base+path, bytes.NewReader(body))
	if err != nil {
		return answer{}, err
	}
	if ctype != "" {
		req.Header.Set("Content-Type", ctype)
	}
	if auth {
		req.SetBasicAuth(admin, adminPw)
	}
	if cookie != "" {
		req.Header.Set("Cookie", cookie)
	}
	c := http.Client{Timeout: timeout, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	r, err := c.Do(req)
	if err != nil {
		return answer{}, err
	}
	defer r.Body.Close()
	b, err := io.ReadAll(r.Body)
	return answer{r.StatusCode, b}, err
}

func initApp() int {
	// CodeIgniter's CSRF check compares the form's token with the cookie's
	const tok = "0123456789abcdef0123456789abcdef"
	f := url.Values{}
	f.Set("csrf_token", tok)
	for k, v := range map[string]string{
		"admin[first_name]": "Hydo", "admin[last_name]": "Admin", "admin[email]": "admin@example.com",
		"admin[phone_number]": "+1 000", "admin[username]": admin, "admin[password]": adminPw,
		"admin[language]": "english", "company[company_name]": "Hydo",
		"company[company_email]": "info@example.com", "company[company_link]": "https://example.com",
	} {
		f.Set(k, v)
	}
	deadline := time.Now().Add(110 * time.Second)
	for {
		a, err := do("GET", "/api/v1/services", "", nil, true, "", 10*time.Second)
		if err == nil && a.code == 200 && bytes.Contains(a.body, []byte(`"id"`)) {
			fmt.Println("eac: installed:", strings.TrimSpace(string(a.body)))
			return 0
		}
		a, err = do("POST", "/installation/perform", "application/x-www-form-urlencoded", []byte(f.Encode()), false, "csrf_cookie="+tok, 30*time.Second)
		fmt.Println("eac: installation:", a.code, strings.TrimSpace(string(a.body)), err)
		if time.Now().After(deadline) {
			fmt.Println("eac: the installation did not finish within 110 s")
			return 1
		}
		time.Sleep(3 * time.Second)
	}
}

// pick chooses the id's slot from the composition's seed.
func pick(id string) string {
	n := atoiDef(os.Getenv("HYDO_SEED"), 0)
	if n < 0 {
		n = -n
	}
	return slots[n%len(slots)]
}

func book(id string) int {
	proc := cmdID()
	slot := pick(id)
	start := day + " " + slot + ":00"
	t, _ := time.Parse("2006-01-02 15:04:05", start)
	end := t.Add(30 * time.Minute).Format("2006-01-02 15:04:05")
	item := id + ";k=" + enc(slot)
	hrec(hist, proc, "invoke", "send", hist, item)
	appendLine(os.Getenv("HYDO_OUTCOMES"), id+" unknown")
	n := strings.TrimPrefix(id, "b")
	body, _ := json.Marshal(map[string]any{"post_data": map[string]any{
		"customer": map[string]any{
			"first_name": "Customer", "last_name": id, "email": "c" + n + "@example.com",
			"phone_number": "+1 555 " + n, "address": "", "city": "", "zip_code": "", "notes": "",
			"timezone": "UTC",
		},
		"appointment": map[string]any{
			"start_datetime": start, "end_datetime": end, "notes": "", "is_unavailability": false,
			"id_users_provider": provider, "id_services": service,
		},
		"manage_mode": false,
	}})
	a, err := do("POST", "/booking/register", "application/json", body, false, "", 20*time.Second)
	var r struct {
		ID      any    `json:"appointment_id"`
		Success *bool  `json:"success"`
		Message string `json:"message"`
	}
	json.Unmarshal(a.body, &r)
	switch {
	case err == nil && a.code == 200 && r.ID != nil:
		sid := fmt.Sprint(r.ID)
		hrec(hist, proc, "ok", "send", hist, item+";o="+enc(sid))
		record(journal, id, "ack", sid+" "+slot)
		event("ea.booking_acked")
		fmt.Println("eac: booked", id, slot, "as appointment", sid)
		return 0
	case err == nil && (strings.Contains(r.Message, "not available") || strings.Contains(r.Message, "already booked")):
		hrec(hist, proc, "fail", "send", hist, item)
		record(journal, id, "failed", "- "+slot)
		fmt.Println("eac: refused", id, slot, r.Message)
		return 1
	default:
		hrec(hist, proc, "info", "send", hist, item)
		record(journal, id, "unknown", "- "+slot)
		fmt.Println("eac: unknown", id, slot, a.code, strings.TrimSpace(string(a.body)), err)
		return 1
	}
}

type appt struct {
	ID         int    `json:"id"`
	Start      string `json:"start"`
	ProviderID int    `json:"providerId"`
	CustomerID int    `json:"customerId"`
}

// appointments reads every appointment through the API.
func appointments() ([]appt, error) {
	a, err := do("GET", "/api/v1/appointments?length=1000", "", nil, true, "", 20*time.Second)
	if err != nil {
		return nil, err
	}
	if a.code != 200 {
		return nil, fmt.Errorf("GET /api/v1/appointments: %d %s", a.code, strings.TrimSpace(string(a.body)))
	}
	var l []appt
	if err := json.Unmarshal(a.body, &l); err != nil {
		return nil, fmt.Errorf("GET /api/v1/appointments: %w: %.200s", err, a.body)
	}
	return l, nil
}

// journalEntries reads the client's own journal: id -> appointment id and slot.
func journalEntries() map[string][2]string {
	m := map[string][2]string{}
	for _, l := range readLines(journal) {
		f := strings.Fields(l)
		if len(f) >= 4 {
			m[f[0]] = [2]string{f[2], f[3]}
		}
	}
	return m
}

func readback() int {
	var l []appt
	var err error
	for end := time.Now().Add(120 * time.Second); ; time.Sleep(2 * time.Second) {
		if l, err = appointments(); err == nil || time.Now().After(end) {
			break
		}
	}
	if err != nil {
		fmt.Println("eac: readback:", err)
		return 1
	}
	have := map[string]bool{}
	for _, x := range l {
		have[strconv.Itoa(x.ID)] = true
	}
	ids, oc, _ := outcomes(journal)
	je := journalEntries()
	var inv, items []string
	for _, id := range ids {
		if oc[id] != "ack" {
			continue // a refused or unknown booking has no appointment id to look up
		}
		sid := je[id][0]
		inv = append(inv, id)
		f := "0"
		if have[sid] {
			f = "1"
		}
		items = append(items, id+";s=ok;f="+f)
	}
	const proc = 100000
	for i := 0; i < len(inv); i += 20 {
		j := min(i+20, len(inv))
		hrec(hist, proc, "invoke", append([]string{"status", hist}, inv[i:j]...)...)
		hrec(hist, proc, "ok", append([]string{"status", hist}, items[i:j]...)...)
	}
	fmt.Printf("eac: readback: %d appointments, %d acknowledged bookings\n", len(l), len(inv))
	return 0
}

// checkSlots fails when one start time of the provider holds two appointments: the booking page
// offers a slot only while it is free, and the service takes one attendant.
func checkSlots() int {
	var l []appt
	var err error
	for end := time.Now().Add(60 * time.Second); ; time.Sleep(2 * time.Second) {
		if l, err = appointments(); err == nil || time.Now().After(end) {
			break
		}
	}
	if err != nil {
		fmt.Println("eac: check:", err)
		return 2
	}
	bookedBy := map[string]string{}
	for id, e := range journalEntries() {
		bookedBy[e[0]] = id
	}
	by := map[string][]appt{}
	for _, x := range l {
		if x.ProviderID == provider {
			by[x.Start] = append(by[x.Start], x)
		}
	}
	var bad []string
	for s, xs := range by {
		if len(xs) > 1 {
			var d []string
			for _, x := range xs {
				who := bookedBy[strconv.Itoa(x.ID)]
				if who == "" {
					who = "?"
				}
				d = append(d, fmt.Sprintf("%d (customer %d, booking %s)", x.ID, x.CustomerID, who))
			}
			bad = append(bad, fmt.Sprintf("%s has %d appointments: %s", s, len(xs), strings.Join(d, ", ")))
		}
	}
	sort.Strings(bad)
	if len(bad) > 0 {
		fmt.Printf("the slot %s of the one-attendant service was booked more than once\n", strings.Join(bad, "; "))
		return 1
	}
	fmt.Printf("eac: check: %d appointments, no slot booked twice\n", len(l))
	return 0
}
