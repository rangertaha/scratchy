package bus

import (
	"context"
	"math/rand/v2"
	"slices"
	"sync"
	"time"

	"github.com/nats-io/nats.go/jetstream"
)

// Own shares jobs out between the instances of a service. Each job is run by
// one instance at a time, which holds a lease on it; when the instance dies the
// lease runs out and another takes the job over. run's context ends when the
// lease is lost. Own returns when ctx ends and every run has.
func (b *Bus) Own(ctx context.Context, service string, wanted func() []string, run func(context.Context, string) error) {
	kv := b.kv[LeasesBucket]
	var mu sync.Mutex
	var wg sync.WaitGroup
	defer wg.Wait()
	owned := map[string]bool{}
	seen := map[string]time.Time{}
	instances, counted := 1, time.Time{}
	for ctx.Err() == nil {
		jobs := wanted()
		// A new job is shared among the instances there are now.
		news := slices.ContainsFunc(jobs, func(j string) bool { _, ok := seen[j]; return !ok })
		if news || time.Since(counted) > 2*time.Second {
			instances, counted = b.instances(ctx, service), time.Now()
		}
		share := (len(jobs) + instances - 1) / instances
		still := make(map[string]time.Time, len(jobs))
		for _, job := range jobs {
			first, ok := seen[job]
			if !ok {
				first = time.Now()
			}
			still[job] = first
			mu.Lock()
			have, load := owned[job], len(owned)
			mu.Unlock()
			// Past its share an instance leaves jobs to the others for a while,
			// and takes them only if nobody does.
			if have || (load >= share && time.Since(first) < overflow) {
				continue
			}
			key := service + "." + job
			rev, err := kv.Create(ctx, key, []byte(b.Instance))
			if err != nil {
				continue // held by another instance
			}
			mu.Lock()
			owned[job] = true
			mu.Unlock()
			wg.Go(func() {
				rctx, cancel := context.WithCancel(ctx)
				held := make(chan uint64, 1)
				go func() { held <- b.hold(rctx, cancel, key, rev) }()
				err := safely(func() error { return run(rctx, job) })
				if err != nil && rctx.Err() == nil {
					b.Log.Error("job owner failed", "service", service, "job", job, "error", err)
					sleep(rctx, 2*time.Second)
				}
				cancel()
				rev := <-held
				// Give the lease up now rather than let it run out.
				dctx, done := context.WithTimeout(context.WithoutCancel(ctx), 2*time.Second)
				_ = kv.Delete(dctx, key, jetstream.LastRevision(rev))
				done()
				mu.Lock()
				delete(owned, job)
				mu.Unlock()
			})
		}
		seen = still
		sleep(ctx, time.Duration(200+rand.IntN(100))*time.Millisecond)
	}
}

// overflow is how long a job may wait for an instance with room for it.
const overflow = 2 * time.Second

// instances counts the live instances of a service, at least one.
func (b *Bus) instances(ctx context.Context, service string) int {
	keys, err := b.kv[RegistryBucket].ListKeysFiltered(ctx, service+".*")
	if err != nil {
		return 1
	}
	n := 0
	for range keys.Keys() {
		n++
	}
	return max(n, 1)
}

// hold renews a lease until ctx ends, and calls lost before anyone else can
// take the lease if it cannot be renewed.
func (b *Bus) hold(ctx context.Context, lost func(), key string, rev uint64) uint64 {
	renewed := time.Now()
	for {
		sleep(ctx, leaseTTL/5)
		if ctx.Err() != nil {
			return rev
		}
		uctx, cancel := context.WithTimeout(ctx, leaseTTL/5)
		asked := time.Now()
		next, err := b.kv[LeasesBucket].Update(uctx, key, []byte(b.Instance), rev)
		cancel()
		if err == nil {
			rev, renewed = next, asked
		} else if time.Since(renewed) > leaseTTL/2 {
			b.Log.Warn("lost a lease", "lease", key, "error", err)
			lost()
			return rev
		}
	}
}
