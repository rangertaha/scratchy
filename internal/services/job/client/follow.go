package client

import (
	"context"
	"encoding/json"

	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
)

// Follow calls fn as a job moves on, with what is known of it, and with each
// event in it; event is nil when it is the job that changed. It returns when
// the job is over, or fn returns an error.
func Follow(ctx context.Context, nc interface {
	JetStream() jetstream.JetStream
	Events(ctx context.Context, job string) (<-chan []byte, error)
}, id string, fn func(j model.JobView, event *analyzerclient.Event) error) error {
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	events, err := nc.Events(ctx, id)
	if err != nil {
		return err
	}
	watch := func(bucket string) (<-chan jetstream.KeyValueEntry, error) {
		kv, err := nc.JetStream().KeyValue(ctx, bucket)
		if err != nil {
			return nil, err
		}
		w, err := kv.Watch(ctx, id, jetstream.IgnoreDeletes())
		if err != nil {
			return nil, err
		}
		return w.Updates(), nil
	}
	jobs, err := watch(bus.JobsBucket)
	if err != nil {
		return err
	}
	stats, err := watch(bus.StatsBucket)
	if err != nil {
		return err
	}
	var v model.JobView
	for {
		var event *analyzerclient.Event
		select {
		case <-ctx.Done():
			return ctx.Err()
		case e, ok := <-jobs:
			if !ok {
				return model.Errorf(model.KindUnavailable, "the connection to NATS was lost")
			}
			if e == nil { // all there was has been read
				if v.ID == "" {
					return model.Errorf(model.KindNotFound, "no job %q is under way", id)
				}
				continue
			}
			if err := json.Unmarshal(e.Value(), &v.Job); err != nil {
				return err
			}
		case e, ok := <-stats:
			if !ok {
				return model.Errorf(model.KindUnavailable, "the connection to NATS was lost")
			}
			if e == nil {
				continue
			}
			var s model.Stats
			if err := json.Unmarshal(e.Value(), &s); err != nil {
				return err
			}
			v.Stats = &s
		case b := <-events:
			event = &analyzerclient.Event{}
			if json.Unmarshal(b, event) != nil {
				continue
			}
		}
		if v.ID == "" {
			continue
		}
		if err := fn(v, event); err != nil {
			return err
		}
		if v.State.Terminal() {
			return nil
		}
	}
}
