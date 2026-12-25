package service

import (
	"context"
	"encoding/json"
	"sync"

	"github.com/rangertaha/scratchy/internal/model"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

const (
	batchItems = 200
	batchBytes = 4 << 20 // half of what NATS takes
)

// batcher saves the items that come up while others are being saved together, in
// one transaction. An item's message is acknowledged once it is saved, so until
// then NATS has it on disk.
type batcher struct {
	db *storeclient.Client
	in chan entry
}

type entry struct {
	record model.Record
	size   int
	done   chan error
}

func (b *batcher) save(ctx context.Context, r model.Record) error {
	data, err := json.Marshal(r)
	if err != nil {
		return err
	}
	e := entry{r, len(data), make(chan error, 1)}
	select {
	case b.in <- e:
	case <-ctx.Done():
		return ctx.Err()
	}
	select {
	case err := <-e.done:
		return err
	case <-ctx.Done():
		return ctx.Err()
	}
}

// run saves batches until ctx ends. done is called after each.
func (b *batcher) run(ctx context.Context, done func()) {
	var next *entry
	for {
		var l []entry
		if next != nil {
			l, next = append(l, *next), nil
		} else {
			select {
			case e := <-b.in:
				l = append(l, e)
			case <-ctx.Done():
				return
			}
		}
		size := l[0].size
	gather:
		for len(l) < batchItems {
			select {
			case e := <-b.in:
				if size += e.size; size > batchBytes {
					next = &e
					break gather
				}
				l = append(l, e)
			default:
				break gather
			}
		}
		b.write(ctx, l)
		done()
	}
}

func (b *batcher) write(ctx context.Context, l []entry) {
	records := make([]model.Record, len(l))
	for i, e := range l {
		records[i] = e.record
	}
	err := b.db.AddItems(ctx, records)
	if err == nil || len(l) == 1 || model.AsError(err).Kind == model.KindUnavailable {
		for _, e := range l {
			e.done <- err
		}
		return
	}
	// One of them may be at fault, which the others should not suffer for.
	var wg sync.WaitGroup
	for _, e := range l {
		wg.Go(func() { e.done <- b.db.AddItems(ctx, []model.Record{e.record}) })
	}
	wg.Wait()
}
