package scratchy_test

import (
	"context"
	"encoding/json"
	"fmt"
	"log/slog"
	"net"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/nats-io/nats.go"
	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy"
)

func Example() {
	scratchy.OnItem.Register("priced", func(*scratchy.Middleware) (func(scratchy.ItemHandler) scratchy.ItemHandler, error) {
		return func(next scratchy.ItemHandler) scratchy.ItemHandler {
			return func(ctx context.Context, i *scratchy.Item) (struct{}, error) {
				if i.Values["price"] == nil {
					return struct{}{}, scratchy.Ignore("no price")
				}
				return next(ctx, i)
			}
		}, nil
	})
	// scratchy.Main()
}

// TestRegister has a middleware from outside used by its block, and drop an item.
func TestRegister(t *testing.T) {
	Example()
	stored := 0
	h, err := scratchy.OnItem.Wrap([]*scratchy.Middleware{{Stage: "pipeline", Name: "priced"}},
		func(context.Context, *scratchy.Item) (struct{}, error) { stored++; return struct{}{}, nil })
	if err != nil {
		t.Fatal(err)
	}
	if _, err := h(t.Context(), &scratchy.Item{Values: map[string]any{"price": 3.5}}); err != nil || stored != 1 {
		t.Errorf("with a price: %v, %d stored", err, stored)
	}
	if _, err := h(t.Context(), &scratchy.Item{}); err == nil || stored != 1 {
		t.Errorf("without a price: %v, %d stored", err, stored)
	}
}

type order struct {
	Item string `json:"item"`
	N    int    `json:"n"`
}

// TestService has a service from outside run among the others: with settings, a method, a
// queue and the items.
func TestService(t *testing.T) {
	handled, called := make(chan order, 9), make(chan error, 1)
	scratchy.RegisterService("orders", func(ctx context.Context, env *scratchy.Env, ready func()) error {
		var cfg struct {
			Most int `hcl:"most"`
		}
		if err := env.Settings.Decode(&cfg); err != nil {
			return err
		}
		if err := scratchy.Serve(ctx, env, "orders", "place", func(ctx context.Context, o order) (int, error) {
			if o.N > cfg.Most {
				return 0, scratchy.Invalid("%d is more than %d", o.N, cfg.Most)
			}
			n, err := scratchy.NewItems(env.Bus).Count(ctx, scratchy.Filter{Type: "price"})
			if err != nil {
				return 0, err
			}
			return int(n) + o.N, env.Bus.Send(ctx, "order", "shop", o.Item, o)
		}); err != nil {
			return err
		}
		go func() {
			n, err := scratchy.Call[order, int](ctx, env.Bus, "orders", "place", order{"tea", 2})
			if err == nil && n != 2 {
				err = fmt.Errorf("the answer is %d", n)
			}
			if _, bad := scratchy.Call[order, int](ctx, env.Bus, "orders", "place", order{"tea", 9}); err == nil && (bad == nil || !strings.Contains(bad.Error(), "9 is more than 5")) {
				err = fmt.Errorf("too many: %v", bad)
			}
			called <- err
		}()
		return scratchy.Work(ctx, env, scratchy.Worker[order]{Kind: "order", Handle: func(_ context.Context, o order) error {
			handled <- o
			return nil
		}}, ready)
	})
	func() {
		defer func() {
			if recover() == nil {
				t.Error("a name can be taken twice")
			}
		}()
		scratchy.RegisterService("store", nil)
	}()

	dir := t.TempDir()
	file := filepath.Join(dir, "scratchy.hcl")
	write := func(more string) {
		t.Helper()
		src := fmt.Sprintf("data_dir = %q\njobs_dir = %q\napi {\n  listen = \"127.0.0.1:0\"\n}\nnats {\n  listen = \"off\"\n}\n", filepath.Join(dir, "data"), dir) + more
		if err := os.WriteFile(file, []byte(src), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	log := slog.New(slog.DiscardHandler)
	write("service \"nobody\" {}\n")
	if err := scratchy.Run(t.Context(), file, log); err == nil || !strings.Contains(err.Error(), "nobody") {
		t.Errorf("settings of a service that is not there: %v", err)
	}
	write("service \"orders\" {\n  most = 5\n}\n")
	ctx, stop := context.WithCancel(t.Context())
	over := make(chan error, 1)
	go func() { over <- scratchy.Run(ctx, file, log) }()
	late := time.After(30 * time.Second)
	select {
	case err := <-called:
		if err != nil {
			t.Error(err)
		}
	case err := <-over:
		t.Fatalf("it stopped: %v", err)
	case <-late:
		t.Fatal("the service was not called")
	}
	select {
	case o := <-handled:
		if o.Item != "tea" || o.N != 2 {
			t.Errorf("handled %+v", o)
		}
	case <-late:
		t.Fatal("the work was not done")
	}
	stop()
	if err := <-over; err != nil {
		t.Errorf("stopped with %v", err)
	}
}

// TestJoin has two services run outside of scratchy: one with this package, and one that
// only speaks NATS and JSON, as docs/architecture.md describes it for other languages.
func TestJoin(t *testing.T) {
	free := func() string {
		l, err := net.Listen("tcp", "127.0.0.1:0")
		if err != nil {
			t.Fatal(err)
		}
		defer func() { _ = l.Close() }()
		return l.Addr().String()
	}
	dir, api, at := t.TempDir(), free(), free()
	file := filepath.Join(dir, "scratchy.hcl")
	src := fmt.Sprintf(`data_dir = %q
jobs_dir = %q
api {
  listen = %q
}
nats {
  listen = %q
  token  = "secret"
  items {
    age  = "48h"
    size = "100MB"
  }
}
`, filepath.Join(dir, "data"), dir, api, at)
	if err := os.WriteFile(file, []byte(src), 0o600); err != nil {
		t.Fatal(err)
	}
	ctx, stop := context.WithCancel(t.Context())
	defer stop()
	log := slog.New(slog.DiscardHandler)
	names := []string{"manager", "instrumentation", "store", "job", "operator", "exporter", "pipeline", "htmlspider", "xmlspider", "webdriver", "downloader", "scheduler", "embedder", "api"}
	over := make(chan error, 2)
	go func() { over <- scratchy.Run(ctx, file, log, names...) }()

	client := scratchy.NewClient("http://"+api, "")
	soon := func(what string, ok func() bool) {
		t.Helper()
		for end := time.Now().Add(30 * time.Second); !ok(); time.Sleep(50 * time.Millisecond) {
			if len(over) > 0 {
				t.Fatalf("%s: stopped with %v", what, <-over)
			}
			if time.Now().After(end) {
				t.Fatalf("%s: nothing happened", what)
			}
		}
	}
	soon("scratchy starts", func() bool { _, err := client.Services(ctx); return err == nil })

	if err := scratchy.Join(ctx, "nats://"+at, "secret", "store", nil, log); err == nil {
		t.Error("a service of scratchy was replaced")
	}
	// The other language.
	nc, err := nats.Connect("nats://"+at, nats.Token("secret"))
	if err != nil {
		t.Fatal(err)
	}
	defer nc.Close()
	if _, err := nc.QueueSubscribe("scratchy.rpc.upper.text", "upper", func(m *nats.Msg) {
		var text string
		if json.Unmarshal(m.Data, &text) != nil || text == "" {
			_ = m.Respond([]byte(`{"error": {"kind": "invalid", "message": "no text"}}`))
			return
		}
		data, _ := json.Marshal(map[string]any{"data": strings.ToUpper(text)})
		_ = m.Respond(data)
	}); err != nil {
		t.Fatal(err)
	}
	now := time.Now().UTC().Format(time.RFC3339)
	beat := func() {
		_ = nc.Publish("scratchy.signal.manager.heartbeat", fmt.Appendf(nil, `{"service": "upper", "instance": "host-1", "version": "1", "pid": 1, "started": %q, "seen": %q}`, now, now))
	}

	answer := make(chan string, 2)
	go func() {
		over <- scratchy.Join(ctx, "nats://"+at, "secret", "asker", func(ctx context.Context, env *scratchy.Env, ready func()) error {
			ready()
			for _, text := range []string{"tea", ""} {
				out, err := scratchy.Call[string, string](ctx, env.Bus, "upper", "text", text)
				answer <- fmt.Sprint(out, err)
			}
			<-ctx.Done()
			return nil
		}, log)
	}()
	for _, want := range []string{"TEA<nil>", "no text"} {
		select {
		case got := <-answer:
			if got != want {
				t.Errorf("answer %q, want %q", got, want)
			}
		case err := <-over:
			t.Fatal(err)
		case <-time.After(30 * time.Second):
			t.Fatal("no answer")
		}
	}
	soon("both are listed", func() bool {
		beat()
		o, err := client.Services(ctx)
		found := map[string]bool{}
		for _, i := range o.Instances {
			found[i.Service] = true
		}
		return err == nil && found["upper"] && found["asker"]
	})

	js, err := jetstream.New(nc)
	if err != nil {
		t.Fatal(err)
	}
	s, err := js.Stream(ctx, "SCRATCHY_ITEMS")
	if err != nil {
		t.Fatal(err)
	}
	if c := s.CachedInfo().Config; c.MaxAge != 48*time.Hour || c.MaxBytes < 90e6 || c.MaxBytes > 110e6 {
		t.Errorf("the one that joined changed the limits: %v, %d", c.MaxAge, c.MaxBytes)
	}
	stop()
	for range 2 {
		if err := <-over; err != nil {
			t.Errorf("stopped with %v", err)
		}
	}
}
