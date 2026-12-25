package service

import (
	"context"
	"encoding/json"
	"log/slog"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/config"
	"github.com/rangertaha/scratchy/pkg/micro"
	"github.com/rangertaha/scratchy/pkg/model"
	"github.com/rangertaha/scratchy/pkg/store"
	jobclient "github.com/rangertaha/scratchy/services/job/client"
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
	s := jobs{Env: &micro.Env{Bus: b, Store: db, Log: slog.New(slog.DiscardHandler)}}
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
	add("old", model.Completed, 48*time.Hour, true, true)
	add("recent", model.Completed, time.Hour, true, true)
	add("uncopied", model.Completed, 48*time.Hour, true, false)
	add("going", model.Running, 0, true, true)
	add("lost", model.Running, 0, false, true)

	if err := s.prune(ctx, now.Add(-keepFinished)); err != nil {
		t.Fatal(err)
	}
	for id, want := range map[string]bool{"old": false, "recent": true, "uncopied": true, "going": true} {
		_, err := jobclient.Load(ctx, b, id)
		if (err == nil) != want {
			t.Errorf("%s in NATS after pruning: %v, want %v", id, err == nil, want)
		}
	}
	if _, err := db.Job(ctx, "old"); err != nil {
		t.Errorf("the pruned run left the database: %v", err)
	}

	missing, err := s.endLost(ctx, nil)
	if err != nil || len(missing) != 1 || !missing["lost"] {
		t.Fatalf("missing once: %v, %v", missing, err)
	}
	if v, _ := db.Job(ctx, "lost"); v.State != model.Running {
		t.Error("ended after missing only once")
	}
	if _, err = s.endLost(ctx, missing); err != nil {
		t.Fatal(err)
	}
	for id, want := range map[string]model.State{"lost": model.Failed, "going": model.Running} {
		if v, err := db.Job(ctx, id); err != nil || v.State != want {
			t.Errorf("%s is %s, want %s (%v)", id, v.State, want, err)
		}
	}
}
