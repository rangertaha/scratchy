package service

import (
	"context"
	"encoding/json"
	"errors"

	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/store"
)

// runs keeps the database from getting something of a run before the run itself: the
// buckets come in no order.
type runs struct {
	b  *bus.Bus
	db *store.Store

	items *items.Items
}

// add stores those of the runs that the database lacks, and returns the ones that NATS
// does not know either, as they were deleted.
func (r runs) add(ctx context.Context, ids ...string) (gone []string, err error) {
	unknown, err := r.db.Unknown(ctx, ids...)
	if err != nil {
		return nil, err
	}
	for _, id := range unknown {
		e, err := r.b.KV(bus.JobsBucket).Get(ctx, id)
		if errors.Is(err, jetstream.ErrKeyNotFound) {
			gone = append(gone, id)
			continue
		}
		if err != nil {
			return nil, err
		}
		var j model.Job
		if err := json.Unmarshal(e.Value(), &j); err != nil {
			return nil, err
		}
		j.Revision = e.Revision()
		if err := r.db.PutJob(ctx, j); err != nil {
			return nil, err
		}
	}
	return gone, nil
}

func (r runs) known(ctx context.Context, id string, save func() error) error {
	gone, err := r.add(ctx, id)
	if err != nil || len(gone) > 0 {
		return err
	}
	if err := save(); model.AsError(err) == nil || model.AsError(err).Kind != model.KindNotFound {
		return err
	}
	return nil // deleted this moment
}

// delete forgets a run and its items.
func (r runs) delete(ctx context.Context, id string) error {
	if err := r.db.DeleteJob(ctx, id); err != nil {
		return err
	}
	return r.items.Drop(ctx, items.Filter{Run: id})
}

// deleteSaved also has NATS forget the runs, or they would be copied again, and the items.
func (r runs) deleteSaved(ctx context.Context, name string) error {
	ids, err := r.db.DeleteSaved(ctx, name)
	if err != nil {
		return err
	}
	for _, id := range ids {
		for _, bucket := range []string{bus.JobsBucket, bus.StatsBucket, bus.ReportsBucket} {
			if err := r.b.KV(bucket).Purge(ctx, id); err != nil && !errors.Is(err, jetstream.ErrKeyNotFound) {
				return err
			}
		}
	}
	return r.items.Drop(ctx, items.Filter{Job: name})
}
