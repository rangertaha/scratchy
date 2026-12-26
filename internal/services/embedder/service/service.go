// Package service is the embedder: it gives URL patterns, sites, item
// types and topics their vectors. It works behind the crawl, which never waits for a model.
package service

import (
	"context"
	"errors"
	"slices"
	"time"

	"github.com/prometheus/client_golang/prometheus"

	"github.com/rangertaha/scratchy/internal/embed"
	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	embedderclient "github.com/rangertaha/scratchy/internal/services/embedder/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

const (
	batch = 64 // texts in one question to the model
	few   = 8  // sites or types at a time, each with its latest items
	past  = 50 // of those items
	// settle is how long a type's vector is good for while more items come.
	settle = 10 * time.Second
)

// Run runs the service. Each kind of vector is made by one instance at a time.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	ready()
	if env.Embed == nil {
		<-ctx.Done()
		return nil
	}
	db := storeclient.New(env.Bus)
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
	e := embedder{env, db, items.New(env.Bus), env.Metrics.Counter("vectors_total", "Vectors made.", "of"),
		env.Metrics.Seconds("embed_seconds", "Time taken by the model for a batch of texts.")}
	env.Bus.Own(ctx, embedderclient.Service, func() []string {
		return []string{model.OfTypes, model.OfPatterns, model.OfDomains, model.OfTopics}
	}, func(ctx context.Context, of string) error {
		size, rest := batch, time.Second
		if of == model.OfDomains || of == model.OfTypes {
			size = few
		}
		if of == model.OfTypes {
			rest = settle
		}
		loop(ctx, env, of, size, rest, func(ctx context.Context) (int, error) { return e.step(ctx, of, size) })
		return nil
	})
	return nil
}

type embedder struct {
	*micro.Env
	db    *storeclient.Client
	items *items.Items
	made  *prometheus.CounterVec
	took  *prometheus.HistogramVec
}

// step makes the vectors of a few that wait for one.
func (e embedder) step(ctx context.Context, of string, size int) (int, error) {
	rows, err := e.db.Unembedded(ctx, of, e.Embed.Name(), size)
	if err != nil || len(rows) == 0 {
		return 0, err
	}
	made := make([][]float32, len(rows))
	if of == model.OfDomains || of == model.OfTypes {
		for i, r := range rows {
			if made[i], err = e.blend(ctx, of, r); err != nil {
				return 0, err
			}
		}
	} else {
		texts := make([]string, len(rows))
		for i, r := range rows {
			texts[i] = r.Text
		}
		if made, err = e.vectors(ctx, texts); err != nil {
			return 0, err
		}
	}
	if err := e.db.SetVectors(ctx, storeclient.Vectors{Of: of, Model: e.Embed.Name(), Rows: rows, Vectors: made}); err != nil {
		return 0, err
	}
	e.made.WithLabelValues(of).Add(float64(len(rows)))
	e.Meter.Handled.Add(1)
	return len(rows), nil
}

// blend makes the vector of a site or a type from what is written about it and its latest
// items.
func (e embedder) blend(ctx context.Context, of string, r model.Unembedded) ([]float32, error) {
	f := items.Filter{Site: r.Name}
	if of == model.OfTypes {
		f = items.Filter{Type: r.Name}
	}
	l, err := e.items.Latest(ctx, f, 0, past)
	if err != nil {
		return nil, err
	}
	texts := []string{r.Text}
	for _, x := range l {
		texts = append(texts, embed.ItemText(x.Data))
	}
	v, err := e.vectors(ctx, texts)
	if err != nil {
		return nil, err
	}
	return embed.Blend(v[0], slices.DeleteFunc(v[1:], func(v []float32) bool { return v == nil })), nil
}

func (e embedder) vectors(ctx context.Context, texts []string) (out [][]float32, err error) {
	for part := range slices.Chunk(texts, batch) {
		start := time.Now()
		v, err := vectors(ctx, e.Embed, part)
		if err != nil {
			return nil, err
		}
		e.took.WithLabelValues().Observe(time.Since(start).Seconds())
		out = append(out, v...)
	}
	return out, nil
}

// loop does one batch after another, and rests when there is less than a full one, or
// longer when the model or the database fails.
func loop(ctx context.Context, env *micro.Env, what string, size int, rest time.Duration, step func(context.Context) (int, error)) {
	wait := time.Second
	for ctx.Err() == nil {
		n, err := step(ctx)
		switch {
		case err != nil && ctx.Err() == nil:
			env.Meter.Errors.Add(1)
			env.Log.Warn("make vectors", "of", what, "error", err, "again_in", wait)
			sleep(ctx, wait)
			wait = min(2*wait, time.Minute)
		case n < size:
			wait = time.Second
			sleep(ctx, rest)
		default:
			wait = time.Second
		}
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
