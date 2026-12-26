package bus

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"runtime/debug"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy/internal/model"
)

// ackWait is how long a message stays with a worker that says nothing. A busy
// worker keeps saying so; one that died loses the message to another.
const ackWait = 15 * time.Second

// maxDeliver is how often a message is tried before it is set aside.
const maxDeliver = 5

// maxAbsent is maxDeliver for work that failed because another service was not
// there. That is not the message's fault, and takes about two hours.
const maxAbsent = 250

// Meter counts what one instance of a service has handled.
type Meter struct {
	Handled, Errors, Busy atomic.Int64
}

// Worker handles one kind of work.
type Worker[T any] struct {
	Kind string
	// Job limits the worker to one job; it is then the job's only consumer.
	Job string
	// Workers is how many messages this instance handles at once.
	Workers int
	// Timeout bounds one message.
	Timeout time.Duration
	Meter   *Meter
	Handle  func(context.Context, T) error
	// Dead is told about a message that kept failing and was set aside. A nil
	// Dead means the message is tried forever.
	Dead func(context.Context, T, error) error
}

func durable(kind, job string) string {
	if job == "" {
		return kind
	}
	return kind + "-" + job
}

// consumer makes a consumer. A cluster refuses for a while when its members are only
// just finding each other.
func (b *Bus) consumer(ctx context.Context, stream string, cfg jetstream.ConsumerConfig) (jetstream.Consumer, error) {
	for end := time.Now().Add(patience); ; {
		c, err := b.create(ctx, stream, cfg)
		var api *jetstream.APIError
		if !errors.As(err, &api) || api.Code != 503 || time.Now().After(end) || ctx.Err() != nil {
			return c, err
		}
		b.Log.Info("waiting for the nats cluster", "error", err)
		sleep(ctx, time.Second)
	}
}

// Work handles messages until ctx ends. Instances that work on the same kind
// share one durable consumer, so NATS spreads the messages between them.
func Work[T any](ctx context.Context, b *Bus, w Worker[T], ready func()) error {
	filter := w.Job
	cfg := jetstream.ConsumerConfig{
		Durable: durable(w.Kind, w.Job), AckPolicy: jetstream.AckExplicitPolicy,
		AckWait: ackWait, MaxDeliver: -1, MaxAckPending: 10000,
	}
	if w.Job == "" {
		filter = "*"
	} else {
		cfg.InactiveThreshold = time.Hour
		// Thousands of jobs come and go, and files for each of them would keep
		// the disk busier than the crawl does. If NATS forgets the consumer,
		// what was not acknowledged is delivered again.
		cfg.MemoryStorage = true
	}
	cfg.FilterSubject = workPrefix + w.Kind + "." + filter
	open := func() (jetstream.Consumer, error) { return b.consumer(ctx, WorkStream, cfg) }
	cons, err := open()
	if err != nil {
		return fmt.Errorf("consumer %s: %w", cfg.Durable, err)
	}
	if ready != nil {
		ready()
	}
	var wg sync.WaitGroup
	for range max(w.Workers, 1) {
		wg.Go(func() {
			cons := cons
			for ctx.Err() == nil {
				if fetch(ctx, b, cons, 1, func(m jetstream.Msg) { w.one(ctx, b, m) }) == nil || ctx.Err() != nil {
					continue
				}
				if again, err := open(); err == nil { // NATS may have restarted without it
					cons = again
				}
			}
		})
	}
	wg.Wait()
	return nil
}

// fetch hands up to n waiting messages to fn, waiting a while for the first.
func fetch(ctx context.Context, b *Bus, cons jetstream.Consumer, n int, fn func(jetstream.Msg)) error {
	fctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	batch, err := cons.Fetch(n, jetstream.FetchContext(fctx))
	if err == nil {
		for m := range batch.Messages() {
			fn(m)
		}
		err = batch.Error()
	}
	if err != nil && ctx.Err() == nil && !errors.Is(err, context.DeadlineExceeded) && !errors.Is(err, jetstream.ErrNoMessages) {
		level := slog.LevelWarn
		if errors.Is(err, jetstream.ErrConsumerLeadershipChanged) || errors.Is(err, jetstream.ErrServerShutdown) {
			level = slog.LevelDebug // another node takes over
		}
		b.Log.Log(ctx, level, "fetch work", "error", err)
		sleep(ctx, time.Second)
		return err
	}
	return nil
}

func (w Worker[T]) one(ctx context.Context, b *Bus, m jetstream.Msg) {
	w.Meter.Busy.Add(1)
	defer w.Meter.Busy.Add(-1)
	tries := uint64(1)
	if md, err := m.Metadata(); err == nil {
		tries = md.NumDelivered
	}
	var v T
	err := json.Unmarshal(m.Data(), &v)
	broken := err != nil
	if !broken {
		hctx, cancel := context.WithTimeout(ctx, w.Timeout)
		go keep(hctx, m)
		err = safely(func() error { return w.Handle(hctx, v) })
		cancel()
	}
	if err == nil {
		w.Meter.Handled.Add(1)
		if err := m.Ack(); err != nil {
			b.Log.Warn("ack", "kind", w.Kind, "error", err)
		}
		return
	}
	if ctx.Err() != nil {
		// Stopping. Hand the message back, but not before the other workers
		// here have stopped too, or one of them would be given it.
		_ = m.NakWithDelay(time.Second)
		return
	}
	w.Meter.Errors.Add(1)
	b.Log.Warn("work failed", "kind", w.Kind, "try", tries, "error", err)
	most := uint64(maxDeliver)
	if !broken && model.AsError(err).Kind == model.KindUnavailable {
		most = maxAbsent
	}
	if !broken && (w.Dead == nil || tries < most) {
		_ = m.NakWithDelay(min(time.Duration(tries)*time.Second, 30*time.Second))
		return
	}
	// Set the message aside first, so it is never lost in between.
	id := fmt.Sprintf("dead.%s.%s", m.Subject(), m.Headers().Get("Nats-Msg-Id"))
	letter := Letter{Kind: w.Kind, Job: lastToken(m.Subject()), Error: err.Error(), At: time.Now().UTC(), Data: m.Data()}
	derr := b.publish(ctx, deadPrefix+w.Kind+"."+letter.Job, id, letter)
	if derr == nil && !broken {
		derr = safely(func() error { return w.Dead(ctx, v, err) })
	}
	if derr != nil {
		b.Log.Error("set aside failed work", "kind", w.Kind, "error", derr)
		_ = m.NakWithDelay(30 * time.Second)
		return
	}
	_ = m.TermWithReason("kept failing")
}

// keep holds on to a message until ctx ends.
func keep(ctx context.Context, m jetstream.Msg) {
	t := time.NewTicker(ackWait / 3)
	defer t.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-t.C:
			_ = m.InProgress()
		}
	}
}

func lastToken(s string) string { return s[strings.LastIndexByte(s, '.')+1:] }

// safely turns a panic in fn, such as one from a parser fed a hostile page,
// into an error.
func safely(fn func() error) (err error) {
	defer func() {
		if r := recover(); r != nil {
			err = fmt.Errorf("panic: %v\n%s", r, debug.Stack())
		}
	}()
	return fn()
}

func sleep(ctx context.Context, d time.Duration) {
	select {
	case <-ctx.Done():
	case <-time.After(d):
	}
}

// Queue is how much work of one kind there is.
type Queue struct {
	// Waiting is what no worker has yet, and Working what one is busy with.
	Waiting, Working int
}

// Queues returns the queues by the kind of work, those of all jobs together.
func (b *Bus) Queues(ctx context.Context) (map[string]Queue, error) {
	s, err := b.js.Stream(ctx, WorkStream)
	if err != nil {
		return nil, err
	}
	out := map[string]Queue{}
	l := s.ListConsumers(ctx)
	for c := range l.Info() {
		kind, _, _ := strings.Cut(c.Name, "-")
		q := out[kind]
		q.Waiting += int(c.NumPending)
		q.Working += c.NumAckPending
		out[kind] = q
	}
	return out, l.Err()
}

// Waiting returns how much work of a kind no worker has yet. It is 0 before the
// first of its workers has started.
func (b *Bus) Waiting(ctx context.Context, kind string) (int, error) {
	c, err := b.js.Consumer(ctx, WorkStream, kind)
	if errors.Is(err, jetstream.ErrConsumerNotFound) {
		return 0, nil
	}
	if err != nil {
		return 0, err
	}
	return int(c.CachedInfo().NumPending), nil
}

// DropConsumer removes a job's own consumer.
func (b *Bus) DropConsumer(ctx context.Context, kind, job string) error {
	return b.drop(ctx, WorkStream, durable(kind, job))
}

func (b *Bus) drop(ctx context.Context, stream, name string) error {
	ctx, cancel := context.WithTimeout(ctx, slow)
	defer cancel()
	err := b.js.DeleteConsumer(ctx, stream, name)
	if err != nil && !errors.Is(err, jetstream.ErrConsumerNotFound) {
		return fmt.Errorf("drop consumer %s: %w", name, err)
	}
	return nil
}

// Events reads one job's events in order. apply gets a batch with the
// sequence number of each event; the batch is acknowledged once it returns.
// The read ends when stop says so and nothing is left.
func Events[T any](ctx context.Context, b *Bus, name, job string, stop func() bool, apply func(context.Context, []T, []uint64) error) error {
	cons, err := b.consumer(ctx, EventStream, jetstream.ConsumerConfig{
		Durable: name + "-" + job, FilterSubject: eventPrefix + job, AckPolicy: jetstream.AckAllPolicy,
		AckWait: 30 * time.Second, InactiveThreshold: time.Hour, MaxAckPending: 1024, MemoryStorage: true,
	})
	if err != nil {
		return err
	}
	for ctx.Err() == nil {
		batch, err := cons.FetchNoWait(512)
		if err != nil {
			return err
		}
		var events []T
		var seqs []uint64
		var last jetstream.Msg
		for m := range batch.Messages() {
			md, err := m.Metadata()
			if err != nil {
				continue
			}
			last = m
			var v T
			if json.Unmarshal(m.Data(), &v) == nil {
				events, seqs = append(events, v), append(seqs, md.Sequence.Stream)
			}
		}
		if last == nil {
			if stop() {
				info, err := cons.Info(ctx)
				if err != nil {
					return err
				}
				if info.NumPending == 0 && info.NumAckPending == 0 {
					return b.drop(ctx, EventStream, name+"-"+job)
				}
			}
			sleep(ctx, 500*time.Millisecond)
			continue
		}
		if err := apply(ctx, events, seqs); err != nil {
			return err
		}
		if err := last.Ack(); err != nil {
			return err
		}
	}
	return ctx.Err()
}

// Letter is a message that kept failing.
type Letter struct {
	Seq   uint64    `json:"seq"`
	Kind  string    `json:"kind"`
	Job   string    `json:"job"`
	Error string    `json:"error"`
	At    time.Time `json:"at"`
	Data  []byte    `json:"data,omitempty"`
}

// Letters calls fn with each dead letter, oldest first, until fn is false.
func (b *Bus) Letters(ctx context.Context, fn func(Letter) (bool, error)) error {
	s, err := b.js.Stream(ctx, DeadStream)
	if err != nil {
		return err
	}
	info, err := s.Info(ctx)
	if err != nil {
		return err
	}
	for seq := info.State.FirstSeq; seq != 0 && seq <= info.State.LastSeq; seq++ {
		m, err := s.GetMsg(ctx, seq)
		if errors.Is(err, jetstream.ErrMsgNotFound) {
			continue
		}
		if err != nil {
			return err
		}
		var l Letter
		if json.Unmarshal(m.Data, &l) != nil {
			continue
		}
		l.Seq = seq
		if more, err := fn(l); err != nil || !more {
			return err
		}
	}
	return nil
}

// Resend queues a dead letter's work again and removes the letter.
func (b *Bus) Resend(ctx context.Context, l Letter) error {
	id := fmt.Sprintf("redrive.%d", l.Seq)
	if err := b.Send(ctx, l.Kind, l.Job, id, json.RawMessage(l.Data)); err != nil {
		return err
	}
	return b.DropLetter(ctx, l.Seq)
}

// DropLetter removes a dead letter; one that is gone already is fine.
func (b *Bus) DropLetter(ctx context.Context, seq uint64) error {
	s, err := b.js.Stream(ctx, DeadStream)
	if err != nil {
		return err
	}
	if _, err := s.GetMsg(ctx, seq); errors.Is(err, jetstream.ErrMsgNotFound) {
		return nil
	}
	return s.DeleteMsg(ctx, seq)
}

// slow is how long a change to a stream or its consumers may take. The server makes them
// one by one, so they wait for each other when many runs start or end together.
const slow = 30 * time.Second

// create makes a consumer, a few at a time. Each run has its own, and the server makes
// them one by one, so those of a thousand runs that start together would time out.
func (b *Bus) create(ctx context.Context, stream string, cfg jetstream.ConsumerConfig) (jetstream.Consumer, error) {
	select {
	case b.creating <- struct{}{}:
	case <-ctx.Done():
		return nil, ctx.Err()
	}
	defer func() { <-b.creating }()
	cctx, cancel := context.WithTimeout(ctx, slow)
	defer cancel()
	return b.js.CreateOrUpdateConsumer(cctx, stream, cfg)
}
