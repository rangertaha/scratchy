// Package natsctl looks into and manages the NATS server scratchy runs on:
// its streams, consumers and key/value buckets, and messages as they pass.
package natsctl

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"
	"unicode/utf8"

	"github.com/nats-io/nats.go"
	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/model"
)

// Admin manages one NATS server or cluster.
type Admin struct {
	nc *nats.Conn
	js jetstream.JetStream
}

// Dial connects to a server.
func Dial(url, token string) (*Admin, error) {
	opts := []nats.Option{nats.Name("scratchy client"), nats.Timeout(5 * time.Second)}
	if token != "" {
		opts = append(opts, nats.Token(token))
	}
	nc, err := nats.Connect(url, opts...)
	if err != nil {
		return nil, fmt.Errorf("connect to NATS at %s: %w", url, err)
	}
	return New(nc)
}

// New uses a connection there is already. Close closes it.
func New(nc *nats.Conn) (*Admin, error) {
	js, err := jetstream.New(nc)
	if err != nil {
		return nil, err
	}
	return &Admin{nc, js}, nil
}

// Close disconnects.
func (a *Admin) Close() { a.nc.Close() }

// Closed reports whether the connection is gone for good.
func (a *Admin) Closed() bool { return a.nc.IsClosed() }

// Info is the server and what JetStream holds.
type Info struct {
	Server    string   `json:"server"`
	Version   string   `json:"version"`
	Cluster   string   `json:"cluster,omitempty"`
	URL       string   `json:"url,omitempty"`
	Peers     []string `json:"peers,omitempty"`
	RTT       string   `json:"rtt"`
	Streams   int      `json:"streams"`
	Consumers int      `json:"consumers"`
	// Bytes stored on disk and in memory.
	Disk   uint64 `json:"disk"`
	Memory uint64 `json:"memory"`
}

// Info describes the server.
func (a *Admin) Info(ctx context.Context) (Info, error) {
	rtt, err := a.nc.RTT()
	if err != nil {
		return Info{}, err
	}
	acc, err := a.js.AccountInfo(ctx)
	if err != nil {
		return Info{}, err
	}
	return Info{
		Server: a.nc.ConnectedServerName(), Version: a.nc.ConnectedServerVersion(), Cluster: a.nc.ConnectedClusterName(),
		URL: a.nc.ConnectedUrlRedacted(), Peers: a.nc.DiscoveredServers(), RTT: rtt.Round(time.Microsecond).String(),
		Streams: acc.Streams, Consumers: acc.Consumers, Disk: acc.Store, Memory: acc.Memory,
	}, nil
}

// Stream is a stream and how full it is. A bucket is a stream named KV_ and
// the bucket's name.
type Stream struct {
	Name      string   `json:"name"`
	Subjects  []string `json:"subjects"`
	Messages  uint64   `json:"messages"`
	Bytes     uint64   `json:"bytes"`
	MaxBytes  int64    `json:"max_bytes,omitempty"`
	MaxAge    string   `json:"max_age,omitempty"`
	Consumers int      `json:"consumers"`
	Replicas  int      `json:"replicas"`
	Leader    string   `json:"leader,omitempty"`
	FirstSeq  uint64   `json:"first_seq"`
	LastSeq   uint64   `json:"last_seq"`
}

func stream(i *jetstream.StreamInfo) Stream {
	s := Stream{
		Name: i.Config.Name, Subjects: i.Config.Subjects, Messages: i.State.Msgs, Bytes: i.State.Bytes, MaxBytes: max(i.Config.MaxBytes, 0),
		Consumers: i.State.Consumers, Replicas: i.Config.Replicas, FirstSeq: i.State.FirstSeq, LastSeq: i.State.LastSeq,
	}
	if i.Config.MaxAge > 0 {
		s.MaxAge = i.Config.MaxAge.String()
	}
	if i.Cluster != nil {
		s.Leader = i.Cluster.Leader
	}
	return s
}

// Streams lists the streams, buckets included.
func (a *Admin) Streams(ctx context.Context) ([]Stream, error) {
	l := a.js.ListStreams(ctx)
	out := []Stream{}
	for i := range l.Info() {
		out = append(out, stream(i))
	}
	slices.SortFunc(out, func(a, b Stream) int { return strings.Compare(a.Name, b.Name) })
	return out, l.Err()
}

func notFound(err error, what, name string) error {
	for _, e := range []error{jetstream.ErrStreamNotFound, jetstream.ErrBucketNotFound, jetstream.ErrKeyNotFound, jetstream.ErrInvalidStreamName, jetstream.ErrInvalidBucketName} {
		if errors.Is(err, e) {
			return model.Errorf(model.KindNotFound, "no %s %q", what, name)
		}
	}
	return err
}

// Consumer is a reader of a stream and how far behind it is.
type Consumer struct {
	Name    string `json:"name"`
	Filter  string `json:"filter,omitempty"`
	Pending uint64 `json:"pending"`
	// Unacked messages are being worked on.
	Unacked     int `json:"unacked"`
	Redelivered int `json:"redelivered"`
	Waiting     int `json:"waiting"`
}

// Consumers lists a stream's consumers.
func (a *Admin) Consumers(ctx context.Context, name string) ([]Consumer, error) {
	s, err := a.js.Stream(ctx, name)
	if err != nil {
		return nil, notFound(err, "stream", name)
	}
	l := s.ListConsumers(ctx)
	out := []Consumer{}
	for i := range l.Info() {
		out = append(out, Consumer{
			Name: i.Name, Filter: strings.Join(append(i.Config.FilterSubjects, i.Config.FilterSubject), " "),
			Pending: i.NumPending, Unacked: i.NumAckPending, Redelivered: i.NumRedelivered, Waiting: i.NumWaiting,
		})
	}
	return out, l.Err()
}

// Message is a message as text. One that is not text is described.
type Message struct {
	Seq     uint64    `json:"seq,omitempty"`
	Subject string    `json:"subject"`
	Time    time.Time `json:"time"`
	Size    int       `json:"size"`
	Data    string    `json:"data"`
}

// shown is the most of one message that is shown.
const shown = 4096

func readable(b []byte) string {
	if !utf8.Valid(b) {
		return fmt.Sprintf("(%d bytes, not text)", len(b))
	}
	if len(b) > shown {
		return strings.ToValidUTF8(string(b[:shown]), "") + fmt.Sprintf("... (%d bytes in all)", len(b))
	}
	return string(b)
}

// Last returns the newest messages of a stream, the newest first, without
// taking them from anyone.
func (a *Admin) Last(ctx context.Context, name string, n int) ([]Message, error) {
	s, err := a.js.Stream(ctx, name)
	if err != nil {
		return nil, notFound(err, "stream", name)
	}
	st := s.CachedInfo().State
	out := []Message{}
	// Sequences whose messages are gone are passed over, but not for ever.
	for seq, tries := st.LastSeq, 0; seq >= max(st.FirstSeq, 1) && st.Msgs > 0 && len(out) < n && tries < 1000; seq, tries = seq-1, tries+1 {
		m, err := s.GetMsg(ctx, seq)
		if errors.Is(err, jetstream.ErrMsgNotFound) {
			continue
		}
		if err != nil {
			return nil, err
		}
		out = append(out, Message{m.Sequence, m.Subject, m.Time, len(m.Data), readable(m.Data)})
	}
	return out, nil
}

// Purge deletes a stream's messages, all of them or those on a subject.
func (a *Admin) Purge(ctx context.Context, name, subject string) (deleted uint64, err error) {
	s, err := a.js.Stream(ctx, name)
	if err != nil {
		return 0, notFound(err, "stream", name)
	}
	before := s.CachedInfo().State.Msgs
	var opts []jetstream.StreamPurgeOpt
	if subject != "" {
		opts = append(opts, jetstream.WithPurgeSubject(subject))
	}
	if err := s.Purge(ctx, opts...); err != nil {
		return 0, err
	}
	i, err := s.Info(ctx)
	if err != nil {
		return 0, err
	}
	return before - min(before, i.State.Msgs), nil
}

func (a *Admin) bucket(ctx context.Context, name string) (jetstream.KeyValue, error) {
	kv, err := a.js.KeyValue(ctx, name)
	return kv, notFound(err, "bucket", name)
}

// Buckets lists the key/value buckets by name.
func (a *Admin) Buckets(ctx context.Context) ([]string, error) {
	l := a.js.KeyValueStoreNames(ctx)
	out := []string{}
	for n := range l.Name() {
		out = append(out, n)
	}
	slices.Sort(out)
	return out, l.Error()
}

// Keys lists the first keys of a bucket. more is set when there are others.
func (a *Admin) Keys(ctx context.Context, bucket string, limit int) (keys []string, more bool, err error) {
	kv, err := a.bucket(ctx, bucket)
	if err != nil {
		return nil, false, err
	}
	l, err := kv.ListKeys(ctx)
	if err != nil {
		return nil, false, err
	}
	defer func() { _ = l.Stop() }()
	keys = []string{}
	for k := range l.Keys() {
		if len(keys) == limit {
			return keys, true, nil
		}
		keys = append(keys, k)
	}
	return keys, false, nil
}

// Get returns the value of a key.
func (a *Admin) Get(ctx context.Context, bucket, key string) ([]byte, error) {
	kv, err := a.bucket(ctx, bucket)
	if err != nil {
		return nil, err
	}
	e, err := kv.Get(ctx, key)
	if err != nil {
		return nil, notFound(err, "key", key)
	}
	return e.Value(), nil
}

// Text is a value as Get found it, made fit to show.
func Text(b []byte) string { return readable(b) }

// Put sets a key.
func (a *Admin) Put(ctx context.Context, bucket, key string, value []byte) error {
	kv, err := a.bucket(ctx, bucket)
	if err != nil {
		return err
	}
	_, err = kv.Put(ctx, key, value)
	return err
}

// Delete removes a key.
func (a *Admin) Delete(ctx context.Context, bucket, key string) error {
	if _, err := a.Get(ctx, bucket, key); err != nil {
		return err
	}
	kv, err := a.bucket(ctx, bucket)
	if err != nil {
		return err
	}
	return kv.Purge(ctx, key)
}

// Publish sends a message.
func (a *Admin) Publish(subject string, data []byte) error {
	if err := a.nc.Publish(subject, data); err != nil {
		return err
	}
	return a.nc.FlushTimeout(5 * time.Second)
}

// Request sends a message and returns the answer.
func (a *Admin) Request(ctx context.Context, subject string, data []byte) ([]byte, error) {
	m, err := a.nc.RequestWithContext(ctx, subject, data)
	if err != nil {
		return nil, err
	}
	return m.Data, nil
}

// Subscribe calls fn with each message on the subjects until ctx ends or fn
// returns false.
func (a *Admin) Subscribe(ctx context.Context, fn func(Message) bool, subjects ...string) error {
	in := make(chan *nats.Msg, 1024)
	for _, s := range subjects {
		sub, err := a.nc.ChanSubscribe(s, in)
		if err != nil {
			return fmt.Errorf("subject %q: %w", s, err)
		}
		defer func() { _ = sub.Unsubscribe() }()
	}
	for {
		select {
		case <-ctx.Done():
			return nil
		case m := <-in:
			if !fn(Message{0, m.Subject, time.Now(), len(m.Data), readable(m.Data)}) {
				return nil
			}
		}
	}
}

// JetStream is the connection's JetStream.
func (a *Admin) JetStream() jetstream.JetStream { return a.js }

// Events returns a job's events as they happen, until ctx ends.
func (a *Admin) Events(ctx context.Context, job string) (<-chan []byte, error) {
	out := make(chan []byte, 1024)
	sub, err := a.nc.Subscribe(bus.EventSubject(job), func(m *nats.Msg) {
		select {
		case out <- m.Data:
		default: // whoever watches is too slow; the job does not wait
		}
	})
	if err != nil {
		return nil, err
	}
	context.AfterFunc(ctx, func() { _ = sub.Unsubscribe() })
	return out, a.nc.Flush()
}
