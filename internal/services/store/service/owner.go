package service

import (
	"context"
	"encoding/json"
	"strings"
	"sync"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/micro"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

const sqliteKey = "sqlite"

// holder is the SQLite file that a cluster uses, and where it is.
type holder struct {
	ID       string `json:"id"`
	Instance string `json:"instance"`
}

// alone runs fn in one instance across the cluster, as an SQLite file is on one
// server. An instance with another file never takes over: its database would be
// empty. One with the same file waits for its turn.
func alone(ctx context.Context, env *micro.Env, fn func(context.Context) error) error {
	id, err := env.Store.ID(ctx)
	if err != nil {
		return err
	}
	kv, mine := env.Bus.KV(bus.DatabaseBucket), holder{id, env.Bus.Instance}
	data, _ := json.Marshal(mine)
	if n := env.Config.NATS; n.URL == "" && n.Cluster == nil {
		// Others can only join this one, so its file is the one that counts.
		if _, err := kv.Put(ctx, sqliteKey, data); err != nil {
			return err
		}
	} else if _, err := kv.Create(ctx, sqliteKey, data); err != nil {
		if !bus.Conflict(err) {
			return err
		}
		var h holder
		if _, err := env.Bus.GetJSON(ctx, bus.DatabaseBucket, sqliteKey, &h); err != nil {
			return err
		}
		if !strings.HasSuffix(h.ID, id) { // it was longer before
			env.Log.Warn("the store service does not run here: the cluster uses the SQLite database of another instance. "+
				"Use PostgreSQL to run several, or delete the key \""+sqliteKey+"\" of the bucket "+bus.DatabaseBucket+" to change to this one",
				"holder", h.Instance)
			return nil
		}
	}
	env.Up()
	ctx, stop := context.WithCancel(ctx)
	defer stop()
	var mu sync.Mutex
	var failed error
	env.Bus.Own(ctx, storeclient.Service, func() []string { return []string{sqliteKey} }, func(ctx context.Context, _ string) error {
		if err := fn(ctx); err != nil && ctx.Err() == nil {
			mu.Lock()
			failed = err
			mu.Unlock()
			stop()
		}
		return nil
	})
	return failed
}
