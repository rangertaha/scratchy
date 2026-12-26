// Package items keeps what jobs extract in a JetStream stream. The database has none of
// it. Each item has a subject of its own,
//
//	scratchy.item.<job>.<run>.<type>.<extractor>.<site>.<key>.<id>
//
// so a reader gets just those it asks for. The key is what a run stores only one of, and
// the id is the CID of the item's content. The oldest go when the stream is full or they
// are too old.
package items

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

const (
	batch = 50
	most  = 16 << 20 // of one list, in bytes
	beat  = time.Second
)

// Filter picks items; what is empty is any.
type Filter struct {
	Job       string // by name
	Run       string
	Type      string // such as article
	Extractor string
	Site      string
	ID        string
}

func (f Filter) subject() string {
	parts := []string{f.Job, f.Run, f.Type, f.Extractor, f.Site}
	for i, p := range parts {
		if parts[i] = "*"; p != "" {
			parts[i] = token(p)
		}
	}
	id := "*"
	if f.ID != "" {
		id = token(f.ID)
	}
	return bus.ItemPrefix + strings.Join(parts, ".") + ".*." + id
}

// token writes a text as one part of a subject.
func token(s string) string {
	if s == "" {
		return "%"
	}
	var b strings.Builder
	for _, c := range []byte(s) {
		if c == '-' || c == '_' || '0' <= c && c <= '9' || 'a' <= c && c <= 'z' || 'A' <= c && c <= 'Z' {
			b.WriteByte(c)
		} else {
			fmt.Fprintf(&b, "%%%02X", c)
		}
	}
	return b.String()
}

// Items reads and writes the stream.
type Items struct{ b *bus.Bus }

// New returns the items of a bus.
func New(b *bus.Bus) *Items { return &Items{b} }

// Add stores an item, unless its run has one with the same key. Its id is made here.
func (s *Items) Add(ctx context.Context, key string, r model.Record) error {
	id, err := ID(r)
	if err != nil {
		return err
	}
	r.Seq, r.ID = 0, id
	job, run, extractor, key := token(r.JobName), token(r.Job), token(r.Item), token(key)
	put := func(kind, extractor, site, id string) string {
		return bus.ItemPrefix + strings.Join([]string{job, run, kind, extractor, site, key, id}, ".")
	}
	return s.b.Once(ctx, put(token(r.Type), extractor, token(weburl.Site(weburl.Host(r.URL))), id), put("*", "*", "*", "*"), r)
}

// Get returns an item by its number.
func (s *Items) Get(ctx context.Context, seq uint64) (r model.Record, err error) {
	stream, err := s.b.JetStream().Stream(ctx, bus.ItemStream)
	if err != nil {
		return r, err
	}
	m, err := stream.GetMsg(ctx, seq)
	if errors.Is(err, jetstream.ErrMsgNotFound) {
		return r, model.Errorf(model.KindNotFound, "no item %d", seq)
	}
	if err != nil {
		return r, err
	}
	err = json.Unmarshal(m.Data, &r)
	r.Seq = seq
	return r, err
}

// Drop forgets the items of a job or a run.
func (s *Items) Drop(ctx context.Context, f Filter) error {
	return s.b.Purge(ctx, bus.ItemStream, f.subject())
}

// Count says how many items there are.
func (s *Items) Count(ctx context.Context, f Filter) (uint64, error) {
	return s.after(ctx, f, 0)
}

// ends are the numbers of the oldest item and of the next one.
func (s *Items) ends(ctx context.Context) (first, next uint64, err error) {
	stream, err := s.b.JetStream().Stream(ctx, bus.ItemStream)
	if err != nil {
		return 0, 0, err
	}
	i := stream.CachedInfo().State
	return i.FirstSeq, i.LastSeq + 1, nil
}

// List returns the items after a number, the oldest first. There are fewer than limit
// when they are large.
func (s *Items) List(ctx context.Context, f Filter, after uint64, limit int) ([]model.Record, error) {
	out, size := []model.Record{}, 0
	enough := errors.New("enough")
	err := s.read(ctx, []string{f.subject()}, after+1, func(r model.Record, n int) error {
		out = append(out, r)
		if size += n; len(out) >= limit || size > most {
			return enough
		}
		return nil
	})
	if errors.Is(err, enough) {
		err = nil
	}
	return out, err
}

// Latest returns the items before a number, or all if that is 0, the newest first. There
// are fewer than limit when they are large.
func (s *Items) Latest(ctx context.Context, f Filter, before uint64, limit int) ([]model.Record, error) {
	first, next, err := s.ends(ctx)
	if err != nil {
		return nil, err
	}
	end, later := next, uint64(0)
	if before > 0 && before < next {
		end = before
		if later, err = s.after(ctx, f, end-1); err != nil {
			return nil, err
		}
	}
	// NATS reads forward only, so look for a number that has a little more than
	// limit items between it and the end.
	from, few := first, end
	for from < end {
		n, err := s.after(ctx, f, max(from, 1)-1)
		if err != nil {
			return nil, err
		}
		n -= min(n, later)
		if n >= uint64(limit) && n <= uint64(2*limit) || few-from <= 1 || n < uint64(limit) && from == first {
			break
		}
		if n >= uint64(limit) {
			first = from // enough from here on
		} else {
			few = from
		}
		from = first + (few-first)/2
		if from == first {
			break
		}
	}
	type sized struct {
		model.Record
		n int
	}
	var l []sized
	over := errors.New("over")
	err = s.read(ctx, []string{f.subject()}, from, func(r model.Record, n int) error {
		if r.Seq >= end {
			return over
		}
		if l = append(l, sized{r, n}); len(l) > limit {
			l = l[1:]
		}
		return nil
	})
	if err != nil && !errors.Is(err, over) {
		return nil, err
	}
	out, size := []model.Record{}, 0
	for _, x := range slices.Backward(l) {
		if size += x.n; size > most && len(out) > 0 {
			break
		}
		out = append(out, x.Record)
	}
	return out, nil
}

// Follow calls fn with the items after a number that match any of the filters, and with
// the ones to come until ctx ends or fn fails. Now and then it calls idle.
func (s *Items) Follow(ctx context.Context, l []Filter, after uint64, fn func(model.Record) error, idle func() error) error {
	from := after + 1
	for {
		var stopped error
		err := s.open(ctx, subjects(l), from, func(c jetstream.Consumer) error {
			at := uint64(0)
			for {
				b, err := c.Fetch(batch, jetstream.FetchMaxWait(beat))
				if err != nil {
					return err
				}
				if _, err := each(b, &at, func(r model.Record, _ int) error {
					from = r.Seq + 1
					stopped = fn(r)
					return stopped
				}); err != nil {
					return err
				}
				if stopped = idle(); stopped != nil {
					return stopped
				}
				if ctx.Err() != nil {
					return ctx.Err()
				}
			}
		})
		if stopped != nil || ctx.Err() != nil {
			return errors.Join(stopped, ctx.Err())
		}
		// NATS went away, or lost the consumer. It goes on after the last one.
		s.b.Log.Debug("follow the items", "error", err)
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(beat):
		}
	}
}

// Read calls fn with the items after a number that match any of the filters, up to the
// last one there is.
func (s *Items) Read(ctx context.Context, l []Filter, after uint64, fn func(model.Record) error) error {
	return s.read(ctx, subjects(l), after+1, func(r model.Record, _ int) error { return fn(r) })
}

// Next is the number that the next item gets.
func (s *Items) Next(ctx context.Context) (uint64, error) {
	_, next, err := s.ends(ctx)
	return next, err
}

func subjects(l []Filter) []string {
	var out []string
	for _, f := range l {
		out = append(out, f.subject())
	}
	return slices.Compact(slices.Sorted(slices.Values(out)))
}

// after counts the items after a number.
func (s *Items) after(ctx context.Context, f Filter, seq uint64) (n uint64, err error) {
	return n, s.open(ctx, []string{f.subject()}, seq+1, func(c jetstream.Consumer) error {
		n = c.CachedInfo().NumPending
		return nil
	})
}

// open makes a consumer for one read. It keeps nothing on disk and needs no answers.
func (s *Items) open(ctx context.Context, of []string, from uint64, fn func(jetstream.Consumer) error) error {
	js := s.b.JetStream()
	cfg := jetstream.ConsumerConfig{
		FilterSubjects: of, DeliverPolicy: jetstream.DeliverByStartSequencePolicy, OptStartSeq: max(from, 1),
		AckPolicy: jetstream.AckNonePolicy, MemoryStorage: true, Replicas: 1, InactiveThreshold: time.Minute,
	}
	c, err := js.CreateConsumer(ctx, bus.ItemStream, cfg)
	if err != nil {
		return err
	}
	defer func() {
		ctx, cancel := context.WithTimeout(context.WithoutCancel(ctx), 5*time.Second)
		defer cancel()
		_ = js.DeleteConsumer(ctx, bus.ItemStream, c.CachedInfo().Name)
	}()
	return fn(c)
}

func (s *Items) read(ctx context.Context, of []string, from uint64, fn func(model.Record, int) error) error {
	return s.open(ctx, of, from, func(c jetstream.Consumer) error {
		at := uint64(0)
		for left := c.CachedInfo().NumPending; at < left; {
			if ctx.Err() != nil {
				return ctx.Err()
			}
			b, err := c.FetchNoWait(int(min(batch, left-at)))
			if err != nil {
				return err
			}
			n, err := each(b, &at, fn)
			if err != nil || n == 0 { // none are left if some were dropped meanwhile
				return err
			}
		}
		return nil
	})
}

// each reads a batch. at is the last one the consumer sent: one that is missed is lost, as
// nothing is acknowledged.
func each(b jetstream.MessageBatch, at *uint64, fn func(model.Record, int) error) (n int, err error) {
	for m := range b.Messages() {
		if err != nil {
			continue // the batch has to be read to its end
		}
		d, bad := m.Metadata()
		if bad != nil {
			err = bad
			continue
		}
		if *at++; d.Sequence.Consumer != *at {
			err = fmt.Errorf("missed %d items", d.Sequence.Consumer-*at)
			continue
		}
		var r model.Record
		if err = json.Unmarshal(m.Data(), &r); err != nil {
			continue
		}
		r.Seq = d.Sequence.Stream
		n++
		err = fn(r, len(m.Data()))
	}
	if err == nil {
		err = b.Error()
	}
	return n, err
}
