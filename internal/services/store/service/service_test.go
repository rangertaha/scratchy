package service

import (
	"context"
	"encoding/json"
	"errors"
	"log/slog"
	"os"
	"path/filepath"
	"reflect"
	"sync/atomic"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/store"
)

func open(t *testing.T, dir string) *store.Store {
	t.Helper()
	db, err := store.Open(&config.Backend{Type: "sqlite"}, dir)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = db.Close() })
	return db
}

func nats(t *testing.T) *bus.Bus {
	t.Helper()
	b, err := bus.Open(t.Context(), &config.NATS{Listen: config.Off, Replicas: 1}, t.TempDir(), slog.New(slog.DiscardHandler))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(b.Close)
	return b
}

// TestUnknownRun has progress come before its run, and after that was deleted.
func TestUnknownRun(t *testing.T) {
	ctx, b, db := t.Context(), nats(t), open(t, t.TempDir())
	r := runs{b, db, items.New(b)}
	id, gone := model.NewID(), model.NewID()
	data, _ := json.Marshal(model.Job{ID: id, Spec: model.Spec{Name: "early"}, State: model.Running})
	if _, err := b.KV(bus.JobsBucket).Create(ctx, id, data); err != nil {
		t.Fatal(err)
	}
	stored := false
	if err := r.known(ctx, id, func() error { stored = true; return nil }); err != nil || !stored {
		t.Errorf("progress of a run that is new: %v, %v", stored, err)
	}
	for _, job := range []string{"early", "other"} {
		if err := r.items.Add(ctx, "x", model.Record{JobName: job, Job: id, Item: "x", URL: "https://a.example/"}); err != nil {
			t.Fatal(err)
		}
	}
	if err := r.known(ctx, gone, func() error { t.Error("saved the progress of a run that was deleted"); return nil }); err != nil {
		t.Error(err)
	}
	if err := db.Lose(ctx, id, "over"); err != nil {
		t.Fatal(err)
	}
	if err := r.deleteSaved(ctx, "early"); err != nil {
		t.Fatal(err)
	}
	if _, err := b.KV(bus.JobsBucket).Get(ctx, id); err == nil {
		t.Error("NATS still has a run of the deleted job")
	}
	if n, err := r.items.Count(ctx, items.Filter{}); err != nil || n != 1 {
		t.Errorf("%d items are left of two jobs, one of them deleted: %v", n, err)
	}
}

// TestOneSQLite has one instance across a cluster use its SQLite file.
func TestOneSQLite(t *testing.T) {
	b := nats(t)
	var running, most atomic.Int32
	run := func(ctx context.Context, dir string) (up, served, over chan struct{}) {
		up, served, over = make(chan struct{}), make(chan struct{}, 9), make(chan struct{})
		env := &micro.Env{
			Bus: b, Log: slog.New(slog.DiscardHandler), Store: open(t, dir), Up: func() { close(up) },
			Config: &config.Config{NATS: &config.NATS{URL: "nats://shared"}},
		}
		go func() {
			defer close(over)
			if err := alone(ctx, env, func(ctx context.Context) error {
				most.Store(max(most.Load(), running.Add(1)))
				defer running.Add(-1)
				served <- struct{}{}
				<-ctx.Done()
				return nil
			}); err != nil {
				t.Error(err)
			}
		}()
		return up, served, over
	}
	soon := func(what string, c chan struct{}) {
		t.Helper()
		select {
		case <-c:
		case <-time.After(20 * time.Second):
			t.Fatalf("%s: nothing happened", what)
		}
	}
	dir := t.TempDir()
	ctx, stop := context.WithCancel(t.Context())
	_, first, stopped := run(ctx, dir)
	soon("the first", first)
	_, other, over := run(t.Context(), t.TempDir())
	soon("one with another file ends", over)
	up, second, _ := run(t.Context(), dir)
	soon("one with the same file is up", up)
	time.Sleep(time.Second)
	if len(other)+len(second) != 0 || most.Load() != 1 {
		t.Fatalf("%d run at once", most.Load())
	}
	stop()
	soon("the first stops", stopped)
	soon("the second takes over", second)
	if most.Load() != 1 {
		t.Errorf("%d ran at once", most.Load())
	}
	if m, _ := filepath.Glob(filepath.Join(dir, "*")); len(m) == 0 {
		t.Error(os.ErrNotExist)
	}
}

// TestEveryMethod asks the store everything its client can.
func TestEveryMethod(t *testing.T) {
	b, db := nats(t), open(t, t.TempDir())
	if err := Serve(t.Context(), b, &bus.Meter{}, db); err != nil {
		t.Fatal(err)
	}
	c := reflect.ValueOf(storeclient.New(b))
	uses := &model.Spec{Rules: []model.Rule{{Extractor: "none"}}}
	for i := range c.NumMethod() {
		name, m := c.Type().Method(i).Name, c.Method(i)
		args := []reflect.Value{reflect.ValueOf(t.Context())}
		for k := 1; k < m.Type().NumIn(); k++ {
			switch in := m.Type().In(k); in {
			case reflect.TypeFor[error]():
				args = append(args, reflect.ValueOf(errors.New("why")))
			case reflect.TypeFor[*model.Spec]():
				args = append(args, reflect.ValueOf(uses))
			case reflect.TypeFor[[]model.Spec]():
				args = append(args, reflect.ValueOf([]model.Spec{{Name: "a", StartURLs: []string{"https://a.example/"}}}))
			default:
				args = append(args, reflect.Zero(in))
			}
		}
		out := m.Call(args)
		if err, _ := out[len(out)-1].Interface().(error); err != nil && model.AsError(err).Kind == model.KindUnavailable {
			t.Errorf("%s: %v", name, err)
		}
	}
}
