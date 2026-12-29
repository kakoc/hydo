// qlc: the test client of the QloApps example, for hydo's workload.
//
//	qlc book <id> [n]  n guests book one room of the room type $QLC_ROOM_TYPE for the same night
//	                   at once (POST /webservice/dispatcher.php?url=bookings, the bookings API);
//	                   the night is 2027-03-01 plus <id> days. An answer 200 or 201 is
//	                   acknowledged, 4xx refused, anything else unknown
//	qlc ready          exit 0 when the webservice answers with the key
//
// The check (checks/final_rooms) reads the bookings in MySQL: the bookings API does not list the
// rooms each booking holds per night.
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
	base     = envDef("QLC_URL", "http://qlo/webservice/dispatcher.php")
	key      = envDef("QLC_KEY", "HYDOCAMPAIGNABWEBSERVICEKEY00001")
	dir      = envDef("QLC_DIR", "/data/qlc")
	roomType = atoiDef(os.Getenv("QLC_ROOM_TYPE"), 1)
	hotel    = atoiDef(os.Getenv("QLC_HOTEL"), 1)
	burst    = atoiDef(os.Getenv("QLC_BURST"), 6)
	journal  = dir + "/outcomes"
	httpc    = &http.Client{Timeout: 60 * time.Second}
)

func main() {
	if len(os.Args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: qlc book <id> [n] | ready")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "book":
		n := burst
		if len(os.Args) > 3 {
			n = atoiDef(os.Args[3], burst)
		}
		os.Exit(book(os.Args[2], n))
	case "ready":
		r, err := httpc.Get(base + "?url=bookings&output_format=JSON&ws_key=" + key)
		if err != nil || r.StatusCode != 200 {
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

// letters: the guest's last name may hold no digits (Customer->lastname is validated as a name).
func letters(s string) string {
	var b strings.Builder
	for _, c := range s {
		if c >= '0' && c <= '9' {
			b.WriteRune('a' + c - '0')
		} else if c != '.' {
			b.WriteRune(c)
		}
	}
	return b.String()
}

func book(id string, n int) int {
	day := time.Date(2027, 3, 1, 0, 0, 0, 0, time.UTC).AddDate(0, 0, atoiDef(id, 0)%300)
	in, out := day.Format("2006-01-02"), day.AddDate(0, 0, 1).Format("2006-01-02")
	var wg sync.WaitGroup
	gate := make(chan struct{})
	res := make([]string, n)
	for k := 1; k <= n; k++ {
		wg.Add(1)
		go func(k int) {
			defer wg.Done()
			g := fmt.Sprintf("b%s.%d", id, k)
			body := map[string]any{"booking": map[string]any{
				"id_property": hotel, "currency": "USD", "booking_status": 1, "payment_status": 3, "source": "hydo",
				"customer_detail": map[string]string{"firstname": "Guest", "lastname": "Guest" + letters(g),
					"email": strings.ReplaceAll(g, ".", "-") + "@hydo.dev", "phone": "0123456789", "address": "1 Main St",
					"city": "Albany", "zip": "12207", "state_code": "NY", "country_code": "US"},
				"payment_detail": map[string]string{"payment_type": "pay at hotel", "payment_method": "cash"},
				"room_types": []map[string]any{{"id_room_type": roomType, "checkin_date": in, "checkout_date": out, "number_of_rooms": 1}},
			}}
			b, _ := json.Marshal(body)
			<-gate
			r, err := httpc.Post(base+"?url=bookings&output_format=JSON&ws_key="+key, "application/json", bytes.NewReader(b))
			st := 0
			var rb []byte
			if err == nil {
				st = r.StatusCode
				rb, _ = io.ReadAll(r.Body)
				r.Body.Close()
			}
			switch {
			case st == 200 || st == 201:
				record(journal, g, "ack", in)
				event("qloapps.booking_acked")
			case st >= 400 && st < 500:
				record(journal, g, "failed", in)
			default:
				record(journal, g, "unknown", in)
				res[k-1] = fmt.Sprintf("%s %d %v %s", g, st, err, short(rb))
			}
		}(k)
	}
	close(gate)
	wg.Wait()
	for _, r := range res {
		if r != "" {
			fmt.Println("booking", r)
		}
	}
	return 0
}
