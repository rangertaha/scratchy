package service

import (
	"context"
	"encoding/json"
	"log/slog"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	storeservice "github.com/rangertaha/scratchy/internal/services/store/service"
	"github.com/rangertaha/scratchy/internal/store"
)

func TestTidy(t *testing.T) {
	ctx, dir := context.Background(), t.TempDir()
	b, err := bus.Open(ctx, &config.NATS{Listen: config.Off, Replicas: 1}, dir, slog.New(slog.DiscardHandler))
	if err != nil {
		t.Fatal(err)
	}
	defer b.Close()
	db, err := store.Open(&config.Backend{Type: "sqlite"}, dir)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = db.Close() }()
	if err := storeservice.Serve(t.Context(), b, &bus.Meter{}, db); err != nil {
		t.Fatal(err)
	}
	s := jobs{Env: &micro.Env{Bus: b, Log: slog.New(slog.DiscardHandler)}, db: storeclient.New(b)}
	now := time.Now()
	add := func(id string, state model.State, ended time.Duration, inNATS, inDB bool) {
		t.Helper()
		j := model.Job{ID: id, Spec: model.Spec{Name: id}, State: state, Created: now}
		if state.Terminal() {
			j.Finished = new(now.Add(-ended))
		}
		j.Revision = 1
		if inNATS {
			data, _ := json.Marshal(j)
			if j.Revision, err = b.KV(bus.JobsBucket).Create(ctx, id, data); err != nil {
				t.Fatal(err)
			}
		}
		if inDB {
			if err := db.PutJob(ctx, j); err != nil {
				t.Fatal(err)
			}
		}
	}
	going, lost := model.NewID(), model.NewID()
	add(going, model.Running, 0, true, true)
	add(lost, model.Running, 0, false, true)

	missing, err := s.endLost(ctx, nil)
	if err != nil || len(missing) != 1 || !missing[lost] {
		t.Fatalf("missing once: %v, %v", missing, err)
	}
	if v, _ := db.Job(ctx, lost); v.State != model.Running {
		t.Error("ended after missing only once")
	}
	if _, err = s.endLost(ctx, missing); err != nil {
		t.Fatal(err)
	}
	for id, want := range map[string]model.State{lost: model.Failed, going: model.Running} {
		if v, err := db.Job(ctx, id); err != nil || v.State != want {
			t.Errorf("%s is %s, want %s (%v)", id, v.State, want, err)
		}
	}
}

// TestFinishedRunsOut has a finished run leave NATS and the services' memory
// by itself.
func TestFinishedRunsOut(t *testing.T) {
	ctx := t.Context()
	b, err := bus.Open(ctx, &config.NATS{Listen: config.Off, Replicas: 1}, t.TempDir(), slog.New(slog.DiscardHandler))
	if err != nil {
		t.Fatal(err)
	}
	defer b.Close()
	view, err := jobclient.New(b).Watch(ctx)
	if err != nil {
		t.Fatal(err)
	}
	revs := map[string]uint64{}
	for _, id := range []string{"over", "going"} {
		data, _ := json.Marshal(model.Job{ID: id, State: model.Running})
		if revs[id], err = b.KV(bus.JobsBucket).Create(ctx, id, data); err != nil {
			t.Fatal(err)
		}
	}
	for end := time.Now().Add(20 * time.Second); view.Len() != 2; time.Sleep(10 * time.Millisecond) {
		if time.Now().After(end) {
			t.Fatalf("%d runs in memory, want 2", view.Len())
		}
	}
	data, _ := json.Marshal(model.Job{ID: "over", State: model.Completed})
	if _, err := b.UpdateFor(ctx, bus.JobsBucket, "over", data, revs["over"]+100, time.Second); !bus.Conflict(err) {
		t.Errorf("a stale update: %v", err)
	}
	if _, err := b.UpdateFor(ctx, bus.JobsBucket, "over", data, revs["over"], time.Second); err != nil {
		t.Fatal(err)
	}
	for end := time.Now().Add(20 * time.Second); view.Len() != 1; time.Sleep(50 * time.Millisecond) {
		if time.Now().After(end) {
			t.Fatalf("%d runs in memory, want 1", view.Len())
		}
	}
	if _, err := jobclient.Load(ctx, b, "over"); kindOf(err) != model.KindNotFound {
		t.Errorf("the finished run: %v", err)
	}
	if _, err := jobclient.Load(ctx, b, "going"); err != nil {
		t.Errorf("the other run: %v", err)
	}
}
