// Package bus is the NATS layer the microservices talk over: durable work and
// events on JetStream, load-balanced requests, and per-job ownership.
package bus

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"log/slog"
	"net"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	"github.com/nats-io/nats-server/v2/server"
	"github.com/nats-io/nats.go"
	"github.com/nats-io/nats.go/jetstream"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
)

// Streams.
const (
	WorkStream   = "SCRATCHY_WORK"
	EventStream  = "SCRATCHY_EVENTS"
	DeadStream   = "SCRATCHY_DEAD"
	ItemStream   = "SCRATCHY_ITEMS"
	ItemPrefix   = "scratchy.item."
	workPrefix   = "scratchy.work."
	eventPrefix  = "scratchy.event."
	deadPrefix   = "scratchy.dead."
	rpcPrefix    = "scratchy.rpc."
	signalPrefix = "scratchy.signal."
)

// Buckets.
const (
	JobsBucket     = "scratchy_jobs"
	StatsBucket    = "scratchy_stats"
	ReportsBucket  = "scratchy_reports"
	FrontierBucket = "scratchy_frontier"
	LeasesBucket   = "scratchy_leases"
	RegistryBucket = "scratchy_registry"
	MetricsBucket  = "scratchy_metrics"
	// SpentBucket counts the bytes downloaded for each run that has a limit.
	SpentBucket = "scratchy_spent"
	// JobFilesBucket remembers which job files were submitted.
	JobFilesBucket = "scratchy_job_files"
	DomainsBucket  = "scratchy_domains"
	// RobotsBucket is a cache the downloaders share.
	RobotsBucket = "scratchy_robots"
	PaceBucket   = "scratchy_pace"
	// DatabaseBucket remembers whose SQLite file a cluster uses.
	DatabaseBucket = "scratchy_database"
)

type bucket struct {
	ttl time.Duration
	max int64
	// memory is for what is renewed every few seconds: a busy disk must not
	// hold it up, and nothing is lost with it.
	memory bool
	// expires lets single keys run out; see UpdateFor.
	expires bool
}

// NATS sets the most bytes of each stream and bucket aside when it is made, so
// together they say how much free disk a new server needs: about 420 MiB.
var buckets = map[string]bucket{
	// A finished run runs out by itself.
	JobsBucket: {expires: true},
	// These go with their run. The time is for what a crash leaves behind, and
	// longer than any crawl should take.
	StatsBucket: {ttl: stateTTL}, ReportsBucket: {ttl: stateTTL}, FrontierBucket: {ttl: stateTTL}, SpentBucket: {ttl: stateTTL},
	// Nothing else holds these, so they stay.
	JobFilesBucket: {}, DomainsBucket: {}, DatabaseBucket: {},
	LeasesBucket:   {ttl: leaseTTL, memory: true},
	RegistryBucket: {ttl: 15 * time.Second, memory: true},
	MetricsBucket:  {ttl: 15 * time.Second, memory: true},
	RobotsBucket:   {ttl: time.Hour, max: 32 << 20},
	PaceBucket:     {ttl: PaceTTL, memory: true},
}

// PaceTTL is how long PaceBucket remembers a host nobody asks.
const PaceTTL = 10 * time.Minute

const (
	leaseTTL   = 10 * time.Second
	stateTTL   = 90 * 24 * time.Hour
	patience   = 2 * time.Minute // how long NATS may take to be there
	markerTTL  = time.Hour       // how long NATS tells watchers that a key ran out
	maxPayload = 8 << 20
)

// errNoStorage is JetStream's "insufficient storage resources available".
const errNoStorage = 10047

// ErrTooLarge is returned for a message the NATS server would refuse.
var ErrTooLarge = errors.New("message is larger than the NATS server accepts")

// Bus is one process's connection to NATS.
type Bus struct {
	Instance string
	Log      *slog.Logger

	nc  *nats.Conn
	js  jetstream.JetStream
	srv *server.Server
	kv  map[string]jetstream.KeyValue
	// creating holds the consumers being made.
	creating chan struct{}
}

// Open connects to the NATS server in cfg, or starts one in this process, and
// makes sure the streams and buckets exist.
func Open(ctx context.Context, cfg *config.NATS, dataDir string, log *slog.Logger) (*Bus, error) {
	host, _ := os.Hostname()
	b := &Bus{creating: make(chan struct{}, 16), Instance: host + "-" + model.NewID()[8:], Log: log, kv: map[string]jetstream.KeyValue{}}
	opts := []nats.Option{
		nats.Name("scratchy " + b.Instance),
		nats.MaxReconnects(-1),
		nats.DisconnectErrHandler(func(_ *nats.Conn, err error) {
			if err != nil {
				log.Warn("nats disconnected", "error", err)
			}
		}),
		nats.ReconnectHandler(func(*nats.Conn) { log.Info("nats reconnected") }),
	}
	target := cfg.URL
	if cfg.Token != "" {
		opts = append(opts, nats.Token(cfg.Token))
	}
	if target == "" {
		if err := b.startServer(cfg, filepath.Join(dataDir, "nats")); err != nil {
			return nil, err
		}
		opts = append(opts, nats.InProcessServer(b.srv))
	}
	ctx, cancel := context.WithTimeout(ctx, patience)
	defer cancel()
	var err error
	for {
		// The server may start after this process, or be on its way to another machine.
		if b.nc, err = nats.Connect(target, opts...); !errors.Is(err, nats.ErrNoServers) || ctx.Err() != nil {
			break
		}
		log.Info("waiting for the nats server")
		sleep(ctx, time.Second)
	}
	if err != nil {
		b.Close()
		return nil, fmt.Errorf("connect to nats: %w", err)
	}
	if b.js, err = jetstream.New(b.nc); err != nil {
		b.Close()
		return nil, err
	}
	// A cluster has no JetStream until enough members are up.
	for {
		// A request made before there is a leader is never answered, so each
		// try gets a time of its own.
		tctx, done := context.WithTimeout(ctx, 10*time.Second)
		err = b.setup(tctx, cfg)
		done()
		if err == nil {
			return b, nil
		}
		var api *jetstream.APIError
		if errors.As(err, &api) && api.ErrorCode == errNoStorage {
			b.Close()
			return nil, fmt.Errorf("not enough free disk for the NATS streams, which take about 420 MiB and the size of items in the nats block: %w", err)
		}
		log.Info("waiting for jetstream", "error", err)
		select {
		case <-ctx.Done():
			b.Close()
			return nil, fmt.Errorf("set up jetstream: %w", err)
		case <-time.After(time.Second):
		}
	}
}

func hostPort(addr string) (string, int, error) {
	h, p, err := net.SplitHostPort(addr)
	if err != nil {
		return "", 0, err
	}
	n, err := strconv.Atoi(p)
	return h, n, err
}

func (b *Bus) startServer(cfg *config.NATS, dir string) error {
	o := &server.Options{
		ServerName: cfg.ServerName, JetStream: true, StoreDir: dir, MaxPayload: maxPayload,
		NoSigs: true, DontListen: cfg.Listen == config.Off, Authorization: cfg.Token,
		DisableJetStreamBanner: true,
	}
	var err error
	if cfg.Listen != config.Off {
		if o.Host, o.Port, err = hostPort(cfg.Listen); err != nil {
			return fmt.Errorf("nats listen: %w", err)
		}
		l, err := Listen(cfg.Listen)
		if err != nil {
			return fmt.Errorf("nats listen: %w; is another scratchy running?", err)
		}
		_ = l.Close()
	}
	if c := cfg.Cluster; c != nil {
		o.Cluster.Name = c.Name
		if o.Cluster.Host, o.Cluster.Port, err = hostPort(c.Listen); err != nil {
			return fmt.Errorf("nats cluster listen: %w", err)
		}
		if cfg.Token != "" {
			o.Cluster.Username, o.Cluster.Password = "scratchy", cfg.Token
		}
		for _, r := range c.Routes {
			u, err := url.Parse(r)
			if err != nil || u.Host == "" {
				return fmt.Errorf("nats cluster route %q: want nats-route://host:port", r)
			}
			if cfg.Token != "" && u.User == nil {
				u.User = url.UserPassword("scratchy", cfg.Token)
			}
			o.Routes = append(o.Routes, u)
		}
	}
	if b.srv, err = server.NewServer(o); err != nil {
		return fmt.Errorf("nats server: %w", err)
	}
	b.srv.SetLoggerV2(serverLog{b.Log}, false, false, false)
	go b.srv.Start()
	if !b.srv.ReadyForConnections(30 * time.Second) {
		b.srv.Shutdown()
		return errors.New("nats server did not start; is another scratchy using " + dir + " or listening on " + cfg.Listen + "?")
	}
	return nil
}

func (b *Bus) setup(ctx context.Context, cfg *config.NATS) error {
	if cfg.Join {
		return b.join(ctx)
	}
	replicas := cfg.Replicas
	age, size := cfg.Items.Limits()
	for _, s := range []jetstream.StreamConfig{
		{Name: WorkStream, Subjects: []string{workPrefix + ">"}, Retention: jetstream.WorkQueuePolicy, MaxAge: 7 * 24 * time.Hour},
		{Name: EventStream, Subjects: []string{eventPrefix + ">"}, MaxAge: 24 * time.Hour, MaxBytes: 256 << 20},
		{Name: DeadStream, Subjects: []string{deadPrefix + ">"}, MaxAge: 7 * 24 * time.Hour, MaxBytes: 64 << 20},
		{Name: ItemStream, Subjects: []string{ItemPrefix + ">"}, MaxAge: age, MaxBytes: size},
	} {
		if s.Name == ItemStream && cfg.Items != nil && cfg.Items.Unset {
			if have, err := b.js.Stream(ctx, s.Name); err == nil { // another server says how much is kept
				s.MaxAge, s.MaxBytes = have.CachedInfo().Config.MaxAge, max(have.CachedInfo().Config.MaxBytes, 0)
			}
		}
		s.Replicas = replicas
		s.Compression = jetstream.S2Compression
		if err := b.ensure(ctx, s); err != nil {
			return fmt.Errorf("stream %s: %w", s.Name, err)
		}
	}
	for name, c := range buckets {
		storage := jetstream.FileStorage
		if c.memory {
			storage = jetstream.MemoryStorage
		}
		var marker time.Duration
		if c.expires {
			marker = markerTTL
		}
		kv, err := b.ensureKV(ctx, jetstream.KeyValueConfig{
			Storage: storage, LimitMarkerTTL: marker,
			Bucket: name, TTL: c.ttl, MaxBytes: c.max, Replicas: replicas, Compression: c.max > 0,
		})
		if err != nil {
			return fmt.Errorf("bucket %s: %w", name, err)
		}
		b.kv[name] = kv
	}
	return nil
}

// join finds the buckets that scratchy made. A program that only adds a service does not
// know the settings of the servers, and must not put its own in their place.
func (b *Bus) join(ctx context.Context) error {
	for name := range buckets {
		kv, err := b.js.KeyValue(ctx, name)
		if err != nil {
			return fmt.Errorf("bucket %s: %w; is scratchy running with this NATS server?", name, err)
		}
		b.kv[name] = kv
	}
	return nil
}

// ensure makes a stream, or changes one whose settings differ. Every node of
// a cluster comes here as it starts, and a write that changes nothing is still
// agreed on by all of them, so there are none.
func (b *Bus) ensure(ctx context.Context, want jetstream.StreamConfig) error {
	s, err := b.js.Stream(ctx, want.Name)
	if errors.Is(err, jetstream.ErrStreamNotFound) {
		_, err = b.js.CreateStream(ctx, want)
		if errors.Is(err, jetstream.ErrStreamNameAlreadyInUse) {
			return nil // another node was first
		}
		return err
	}
	if err != nil {
		return err
	}
	have := s.CachedInfo().Config
	if have.MaxAge == want.MaxAge && max(have.MaxBytes, 0) == want.MaxBytes && have.Replicas == want.Replicas {
		return nil
	}
	have.MaxAge, have.MaxBytes, have.Replicas = want.MaxAge, want.MaxBytes, want.Replicas
	_, err = b.js.UpdateStream(ctx, have)
	return err
}

func (b *Bus) ensureKV(ctx context.Context, want jetstream.KeyValueConfig) (jetstream.KeyValue, error) {
	kv, err := b.js.KeyValue(ctx, want.Bucket)
	if errors.Is(err, jetstream.ErrBucketNotFound) {
		kv, err = b.js.CreateKeyValue(ctx, want)
		if errors.Is(err, jetstream.ErrBucketExists) {
			return b.js.KeyValue(ctx, want.Bucket)
		}
		return kv, err
	}
	if err != nil {
		return nil, err
	}
	st, err := kv.Status(ctx)
	if err != nil {
		return nil, err
	}
	have := st.Config()
	if have.Storage != want.Storage { // NATS cannot move a bucket
		if want.Storage != jetstream.MemoryStorage {
			return kv, nil
		}
		if err := b.js.DeleteKeyValue(ctx, want.Bucket); err != nil {
			return nil, err
		}
		return b.js.CreateOrUpdateKeyValue(ctx, want)
	}
	if have.TTL == want.TTL && have.LimitMarkerTTL == want.LimitMarkerTTL && max(have.MaxBytes, 0) == want.MaxBytes && have.Replicas == want.Replicas {
		return kv, nil
	}
	return b.js.UpdateKeyValue(ctx, want)
}

// Close disconnects, and stops the server if this process runs it.
func (b *Bus) Close() {
	if b.nc != nil {
		_ = b.nc.FlushTimeout(2 * time.Second)
		b.nc.Close()
	}
	if b.srv != nil {
		b.srv.Shutdown()
		b.srv.WaitForShutdown()
	}
}

// EventSubject is where a job's events are published.
func EventSubject(job string) string { return eventPrefix + job }

// Conn is the connection, for the tools that manage NATS.
func (b *Bus) Conn() *nats.Conn { return b.nc }

// JetStream is for the packages that keep something in a stream of their own.
func (b *Bus) JetStream() jetstream.JetStream { return b.js }

// KV returns a bucket.
func (b *Bus) KV(bucket string) jetstream.KeyValue { return b.kv[bucket] }

// GetJSON reads key into v and reports whether it is there.
func (b *Bus) GetJSON(ctx context.Context, bucket, key string, v any) (bool, error) {
	e, err := b.kv[bucket].Get(ctx, key)
	if NotFound(err) {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return true, json.Unmarshal(e.Value(), v)
}

// PutJSON stores v under key.
func (b *Bus) PutJSON(ctx context.Context, bucket, key string, v any) error {
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	_, err = b.kv[bucket].Put(ctx, key, data)
	return err
}

// UpdateFor is a bucket's Update for a value that runs out after ttl, unless
// it is updated again before. Watchers see that as a deletion. Only buckets
// whose keys expire take one.
func (b *Bus) UpdateFor(ctx context.Context, bucket, key string, data []byte, rev uint64, ttl time.Duration) (uint64, error) {
	ack, err := b.js.Publish(ctx, "$KV."+bucket+"."+key, data, jetstream.WithExpectLastSequencePerSubject(rev), jetstream.WithMsgTTL(ttl))
	if err != nil {
		return 0, err
	}
	return ack.Sequence, nil
}

// PutManyJSON stores many values at once, waiting for all of them.
func PutManyJSON[T any](ctx context.Context, b *Bus, bucket string, values map[string]T) error {
	acks := make([]jetstream.PubAckFuture, 0, len(values))
	for key, v := range values {
		data, err := json.Marshal(v)
		if err != nil {
			return err
		}
		ack, err := b.js.PublishAsync("$KV."+bucket+"."+key, data)
		if err != nil {
			return err
		}
		acks = append(acks, ack)
	}
	for _, a := range acks {
		select {
		case <-a.Ok():
		case err := <-a.Err():
			return err
		case <-ctx.Done():
			return ctx.Err()
		}
	}
	return nil
}

// PurgeKeys forgets every key that matches pattern.
func (b *Bus) PurgeKeys(ctx context.Context, bucket, pattern string) error {
	return b.Purge(ctx, "KV_"+bucket, "$KV."+bucket+"."+pattern)
}

// PurgeWork drops all the work queued for a job.
func (b *Bus) PurgeWork(ctx context.Context, job string) error {
	return b.Purge(ctx, WorkStream, workPrefix+"*."+job)
}

// Purge drops what a stream has under a subject.
func (b *Bus) Purge(ctx context.Context, stream, subject string) error {
	ctx, cancel := context.WithTimeout(ctx, slow)
	defer cancel()
	s, err := b.js.Stream(ctx, stream)
	if err == nil {
		err = s.Purge(ctx, jetstream.WithPurgeSubject(subject))
	}
	if err != nil {
		return fmt.Errorf("purge %s: %w", stream, err)
	}
	return nil
}

// PendingWork counts a job's messages of one kind that are not finished.
func (b *Bus) PendingWork(ctx context.Context, kind, job string) (uint64, error) {
	s, err := b.js.Stream(ctx, WorkStream)
	if err != nil {
		return 0, err
	}
	subject := workPrefix + kind + "." + job
	info, err := s.Info(ctx, jetstream.WithSubjectFilter(subject))
	if err != nil {
		return 0, err
	}
	return info.State.Subjects[subject], nil
}

// Send queues work of a kind for a job. Exactly one instance of the service
// that handles the kind gets it. A repeated id is dropped for two minutes.
func (b *Bus) Send(ctx context.Context, kind, job, id string, v any) error {
	return b.publish(ctx, workPrefix+kind+"."+job, kind+"."+job+"."+id, v)
}

// Emit records an event of a job. A repeated id is dropped for two minutes.
func (b *Bus) Emit(ctx context.Context, job, id string, v any) error {
	return b.publish(ctx, eventPrefix+job, job+"."+id, v)
}

// Once stores v under a subject, unless there is something already that matches.
func (b *Bus) Once(ctx context.Context, subject, match string, v any) error {
	if err := b.put(ctx, subject, v, jetstream.WithExpectLastSequenceForSubject(0, match)); !Conflict(err) {
		return err
	}
	return nil
}

func (b *Bus) publish(ctx context.Context, subject, id string, v any) error {
	return b.put(ctx, subject, v, jetstream.WithMsgID(id))
}

func (b *Bus) put(ctx context.Context, subject string, v any, opt jetstream.PublishOpt) error {
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	if int64(len(data))+1024 > b.nc.MaxPayload() {
		return ErrTooLarge
	}
	_, err = b.js.Publish(ctx, subject, data, opt)
	return err
}

type serverLog struct{ l *slog.Logger }

func (s serverLog) Noticef(f string, a ...any) { s.l.Debug(fmt.Sprintf(f, a...), "from", "nats") }
func (s serverLog) Warnf(f string, a ...any)   { s.l.Warn(fmt.Sprintf(f, a...), "from", "nats") }
func (s serverLog) Fatalf(f string, a ...any)  { s.l.Error(fmt.Sprintf(f, a...), "from", "nats") }
func (s serverLog) Errorf(f string, a ...any) {
	level := slog.LevelError
	if strings.Contains(f, "connect to route") { // repeated every second while a node is down
		level = slog.LevelDebug
	}
	s.l.Log(context.Background(), level, fmt.Sprintf(f, a...), "from", "nats")
}
func (s serverLog) Debugf(string, ...any) {}
func (s serverLog) Tracef(string, ...any) {}

// NotFound reports whether a bucket has no such key.
func NotFound(err error) bool {
	return errors.Is(err, jetstream.ErrKeyNotFound) || errors.Is(err, jetstream.ErrInvalidKey)
}

// Conflict reports whether a key changed since it was read.
func Conflict(err error) bool {
	var api *jetstream.APIError
	return errors.Is(err, jetstream.ErrKeyExists) ||
		(errors.As(err, &api) && api.ErrorCode == jetstream.JSErrCodeStreamWrongLastSequence)
}

// Each calls fn with every value in a bucket.
func (b *Bus) Each(ctx context.Context, name string, fn func([]byte)) error {
	return b.EachOf(ctx, name, ">", fn)
}

// EachOf is Each for the keys that match a pattern.
func (b *Bus) EachOf(ctx context.Context, name, keys string, fn func([]byte)) error {
	w, err := b.kv[name].Watch(ctx, keys, jetstream.IgnoreDeletes())
	if err != nil {
		return err
	}
	defer func() { _ = w.Stop() }()
	for {
		select {
		case e, ok := <-w.Updates():
			if !ok || e == nil {
				return ctx.Err()
			}
			fn(e.Value())
		case <-ctx.Done():
			return ctx.Err()
		}
	}
}
