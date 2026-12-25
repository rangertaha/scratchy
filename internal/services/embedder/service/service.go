// Package service is the embedder: it gives items, URL patterns and sites their
// vectors. It works behind the crawl, which never waits for a model.
package service

import (
	"context"
	"errors"
	"time"

	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	embedderclient "github.com/rangertaha/scratchy/internal/services/embedder/client"
	exporterclient "github.com/rangertaha/scratchy/internal/services/exporter/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

const (
	batch = 64
	// settle is how long a type's vector is good for while more items come.
	settle = 10 * time.Second
	// many items that wait to be stored go first, but not for longer than patience,
	// or a long crawl would leave all vectors to its end.
	many     = 50
	patience = 10 * time.Second
)

// Run runs the service. Each kind of vector is made by one instance at a time.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	db := storeclient.New(env.Bus)
	classified := env.Metrics.Counter("items_classified_total", "Items given their type.")
	classify := func(ctx context.Context) (int, error) {
		n, err := db.ClassifyItems(ctx, batch)
		classified.WithLabelValues().Add(float64(n))
		return n, err
	}
	ready()
	if env.Embed == nil {
		env.Bus.Own(ctx, embedderclient.Service, func() []string { return []string{model.OfTypes} }, func(ctx context.Context, of string) error {
			loop(ctx, env, of, classify)
			return nil
		})
		return nil
	}
	name := env.Embed.Name()
	for wait := time.Second; ; wait = min(2*wait, time.Minute) {
		err := db.Embedded(ctx, name)
		if ctx.Err() != nil {
			return nil
		}
		if err == nil {
			break
		}
		env.Log.Warn("tell the database which model makes the vectors", "error", err, "again_in", wait)
		sleep(ctx, wait)
	}
	made := env.Metrics.Counter("vectors_total", "Vectors made.", "of")
	took := env.Metrics.Seconds("embed_seconds", "Time taken by the model for a batch of texts.")
	step := func(ctx context.Context, of string) (int, error) {
		rows, err := db.Unembedded(ctx, of, name, batch)
		if err != nil || len(rows) == 0 {
			return 0, err
		}
		texts := make([]string, len(rows))
		for i, r := range rows {
			texts[i] = r.Text
		}
		start := time.Now()
		vectors, err := vectors(ctx, env.Embed, texts)
		if err != nil {
			return 0, err
		}
		took.WithLabelValues().Observe(time.Since(start).Seconds())
		if err := db.SetVectors(ctx, storeclient.Vectors{Of: of, Model: name, Rows: rows, Vectors: vectors}); err != nil {
			return 0, err
		}
		made.WithLabelValues(of).Add(float64(len(rows)))
		env.Meter.Handled.Add(1)
		return len(rows), nil
	}
	next := time.Time{}
	typed := func(ctx context.Context) (int, error) {
		n, err := classify(ctx)
		if err != nil || n > 0 || time.Now().Before(next) {
			return n, err
		}
		next = time.Now().Add(settle)
		_, err = step(ctx, model.OfTypes)
		return 0, err
	}
	env.Bus.Own(ctx, embedderclient.Service, func() []string { return []string{model.OfTypes, model.OfItems, model.OfPatterns, model.OfDomains} }, func(ctx context.Context, of string) error {
		if of == model.OfTypes {
			loop(ctx, env, of, typed)
		} else {
			loop(ctx, env, of, func(ctx context.Context) (int, error) { return step(ctx, of) })
		}
		return nil
	})
	return nil
}

// loop does one batch after another, and waits a second when there is less than
// a full one, or longer when the model or the database fails.
func loop(ctx context.Context, env *micro.Env, what string, step func(context.Context) (int, error)) {
	wait := time.Second
	for ctx.Err() == nil {
		yield(ctx, env)
		n, err := step(ctx)
		switch {
		case err != nil && ctx.Err() == nil:
			env.Meter.Errors.Add(1)
			env.Log.Warn("make vectors", "of", what, "error", err, "again_in", wait)
			sleep(ctx, wait)
			wait = min(2*wait, time.Minute)
		case n < batch:
			wait = time.Second
			sleep(ctx, wait)
		default:
			wait = time.Second
		}
	}
}

// yield waits while the crawl has items to store: SQLite has one writer at a time,
// and vectors can come later.
func yield(ctx context.Context, env *micro.Env) {
	for end := time.Now().Add(patience); time.Now().Before(end) && ctx.Err() == nil; {
		if n, err := env.Bus.Waiting(ctx, exporterclient.KindExport); err != nil || n < many {
			return
		}
		sleep(ctx, 200*time.Millisecond)
	}
}

// vectors asks the model. A text it refuses goes without a vector rather than
// hold up the others.
func vectors(ctx context.Context, e embed.Embedder, texts []string) ([][]float32, error) {
	out, err := e.Embed(ctx, texts, false)
	if !errors.Is(err, embed.ErrRejected) {
		return out, err
	}
	out = make([][]float32, len(texts))
	refused := 0
	for i, t := range texts {
		v, one := e.Embed(ctx, []string{t}, false)
		if errors.Is(one, embed.ErrRejected) {
			refused++
			continue
		}
		if one != nil {
			return nil, one
		}
		out[i] = v[0]
	}
	if refused == len(texts) && refused > 1 {
		return nil, err // it is not the texts
	}
	return out, nil
}

func sleep(ctx context.Context, d time.Duration) {
	select {
	case <-ctx.Done():
	case <-time.After(d):
	}
}
