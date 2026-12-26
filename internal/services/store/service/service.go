// Package service is the store: the only service that opens the database. The
// others ask it through its client.
package service

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
)

type keeper struct{ *micro.Env }

// Run runs the service. With SQLite one instance in the whole cluster does.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	k := keeper{env}
	if env.Store.Local() {
		return alone(ctx, env, func(ctx context.Context) error { return k.run(ctx, ready) })
	}
	return k.run(ctx, ready)
}

func (k keeper) run(ctx context.Context, ready func()) error {
	ctx, stop := context.WithCancel(ctx)
	defer stop()
	if err := Serve(ctx, k.Bus, k.Meter, k.Store); err != nil {
		return err
	}
	r := runs{k.Bus, k.Store, items.New(k.Bus)}
	errs := make(chan error, 3)
	for bucket, save := range map[string]func(context.Context, []byte, uint64) error{
		bus.JobsBucket: func(ctx context.Context, data []byte, rev uint64) error {
			var j model.Job
			if err := json.Unmarshal(data, &j); err != nil {
				return err
			}
			j.Revision = rev
			return k.Store.PutJob(ctx, j)
		},
		bus.StatsBucket: func(ctx context.Context, data []byte, rev uint64) error {
			var s model.Stats
			if err := json.Unmarshal(data, &s); err != nil {
				return err
			}
			return r.known(ctx, s.Job, func() error { return k.Store.PutStats(ctx, s, rev) })
		},
		bus.ReportsBucket: func(ctx context.Context, data []byte, rev uint64) error {
			var p model.Report
			if err := json.Unmarshal(data, &p); err != nil {
				return err
			}
			return r.known(ctx, p.Job, func() error { return k.Store.PutReport(ctx, p, rev) })
		},
	} {
		go func() { errs <- k.mirror(ctx, bucket, save) }()
	}
	ready()
	select {
	case <-ctx.Done():
		return nil
	case err := <-errs:
		if ctx.Err() != nil {
			return nil
		}
		return err
	}
}

// mirror copies a bucket into the database as it changes, so jobs outlive
// NATS and can be listed.
func (k keeper) mirror(ctx context.Context, bucket string, save func(context.Context, []byte, uint64) error) error {
	w, err := k.Bus.KV(bucket).WatchAll(ctx, jetstream.IgnoreDeletes())
	if err != nil {
		return err
	}
	for e := range w.Updates() {
		if e == nil {
			continue
		}
		for try := 1; ; try++ {
			err := save(ctx, e.Value(), e.Revision())
			if err == nil || ctx.Err() != nil {
				break
			}
			k.Log.Error("save to the database", "bucket", bucket, "key", e.Key(), "error", err)
			if try == 5 {
				return err // restart, and read the bucket from the start
			}
			time.Sleep(time.Duration(try) * time.Second)
		}
	}
	if ctx.Err() == nil {
		return errors.New("watching " + bucket + " stopped")
	}
	return nil
}
