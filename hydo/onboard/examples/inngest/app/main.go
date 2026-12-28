// iga: the test application of the Inngest example (bug campaign AA): an app on the Inngest Go SDK
// that serves three functions at :3000/api/inngest. Each function's one step appends a line to the
// effects file $IGA_FX (synced) before it returns:
//
//	run   (event aa/run)                       "run <k> <run id> <attempt> <boot> <mono ns>"
//	idem  (event aa/idem, idempotency key
//	       event.data.key)                     "idem <key> <run id> <attempt> <boot> <mono ns>"
//	lim   (event aa/lim, concurrency limit 1
//	       per event.data.acct)                "lim-start <acct> <run id> <k> <boot> <mono ns>",
//	                                           then 400 ms later "lim-end ..."
package main

import (
	"context"
	"fmt"
	"log/slog"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"syscall"
	"time"
	"unsafe"

	"github.com/inngest/inngestgo"
	"github.com/inngest/inngestgo/step"
)

type data struct {
	K    string `json:"k"`
	Key  string `json:"key"`
	Acct string `json:"acct"`
}

var (
	fx   = envDef("IGA_FX", "/fx/effects")
	mu   sync.Mutex
	boot string
)

func envDef(k, d string) string {
	if v := os.Getenv(k); v != "" {
		return v
	}
	return d
}

func monoNs() string {
	var ts syscall.Timespec
	syscall.Syscall(syscall.SYS_CLOCK_GETTIME, 1, uintptr(unsafe.Pointer(&ts)), 0)
	return strconv.FormatInt(ts.Nano(), 10)
}

func effect(parts ...string) {
	mu.Lock()
	defer mu.Unlock()
	os.MkdirAll(filepath.Dir(fx), 0o755)
	f, err := os.OpenFile(fx, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o644)
	if err != nil {
		panic(err)
	}
	f.WriteString(strings.Join(append(parts, boot, monoNs()), " ") + "\n")
	f.Sync()
	f.Close()
}

func main() {
	b, _ := os.ReadFile("/proc/sys/kernel/random/boot_id")
	boot = strings.TrimSpace(string(b))
	client, err := inngestgo.NewClient(inngestgo.ClientOpts{AppID: "hydo-aa",
		Logger: slog.New(slog.NewTextHandler(os.Stderr, &slog.HandlerOptions{Level: slog.LevelInfo}))})
	if err != nil {
		panic(err)
	}
	must := func(_ any, err error) {
		if err != nil {
			panic(err)
		}
	}
	must(inngestgo.CreateFunction(client, inngestgo.FunctionOpts{ID: "run"},
		inngestgo.EventTrigger("aa/run", nil),
		func(ctx context.Context, in inngestgo.Input[data]) (any, error) {
			return step.Run(ctx, "work", func(ctx context.Context) (string, error) {
				effect("run", in.Event.Data.K, in.InputCtx.RunID, strconv.Itoa(in.InputCtx.Attempt))
				return "ok", nil
			})
		}))
	key := "event.data.key"
	must(inngestgo.CreateFunction(client, inngestgo.FunctionOpts{ID: "idem", Idempotency: &key},
		inngestgo.EventTrigger("aa/idem", nil),
		func(ctx context.Context, in inngestgo.Input[data]) (any, error) {
			return step.Run(ctx, "work", func(ctx context.Context) (string, error) {
				effect("idem", in.Event.Data.Key, in.InputCtx.RunID, strconv.Itoa(in.InputCtx.Attempt))
				return "ok", nil
			})
		}))
	acct := "event.data.acct"
	must(inngestgo.CreateFunction(client, inngestgo.FunctionOpts{ID: "lim",
		Concurrency: &inngestgo.ConfigConcurrency{Step: []inngestgo.ConfigStepConcurrency{{Limit: 1, Key: &acct}}}},
		inngestgo.EventTrigger("aa/lim", nil),
		func(ctx context.Context, in inngestgo.Input[data]) (any, error) {
			return step.Run(ctx, "work", func(ctx context.Context) (string, error) {
				effect("lim-start", in.Event.Data.Acct, in.InputCtx.RunID, in.Event.Data.K)
				time.Sleep(400 * time.Millisecond)
				effect("lim-end", in.Event.Data.Acct, in.InputCtx.RunID, in.Event.Data.K)
				return "ok", nil
			})
		}))
	fmt.Println("iga: serving :3000/api/inngest")
	http.Handle("/api/inngest", client.Serve())
	http.HandleFunc("/healthz", func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(200) })
	fmt.Println(http.ListenAndServe(":3000", nil))
	os.Exit(1)
}
