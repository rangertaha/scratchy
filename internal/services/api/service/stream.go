package service

import (
	"context"
	"encoding/json"
	"net/http"
	"slices"
	"strconv"
	"time"

	"github.com/rangertaha/scratchy/internal/items"
	"github.com/rangertaha/scratchy/internal/model"
)

// beat is how often a quiet stream sends an empty line, which shows both sides that the
// other is there.
const beat = 15 * time.Second

// stream sends items as JSON lines as they are stored, until the client goes.
func (a *api) stream(w http.ResponseWriter, r *http.Request) {
	ctx, q := r.Context(), r.URL.Query()
	types, err := a.db.Types(ctx)
	if err != nil {
		a.fail(w, err)
		return
	}
	for _, t := range q["type"] {
		if !slices.ContainsFunc(types, func(x model.SavedType) bool { return x.Name == t }) {
			a.fail(w, model.Errorf(model.KindNotFound, "no item type %q", t))
			return
		}
	}
	from := []items.Filter{} // jobs, and runs of other jobs
	for _, j := range q["job"] {
		if _, err := a.db.SavedJob(ctx, j); err == nil {
			from = append(from, items.Filter{Job: j})
		} else if model.AsError(err).Kind != model.KindNotFound {
			a.fail(w, err)
			return
		}
	}
	for _, j := range q["job"] {
		if slices.Contains(from, items.Filter{Job: j}) {
			continue
		}
		v, err := a.db.Job(ctx, j)
		if err != nil {
			a.fail(w, model.Errorf(model.KindNotFound, "no job or run %q", j))
			return
		}
		if !slices.Contains(from, items.Filter{Job: v.Spec.Name}) { // NATS wants no two filters for one item
			from = append(from, items.Filter{Job: v.Spec.Name, Run: j})
		}
	}
	if len(from) == 0 {
		from = append(from, items.Filter{})
	}
	of := from
	if kinds := q["type"]; len(kinds) > 0 {
		of = nil
		for _, f := range from {
			for _, t := range kinds {
				f.Type = t
				of = append(of, f)
			}
		}
	}
	after := uint64(0)
	if v := q.Get("after"); v == "" {
		next, err := a.items.Next(ctx)
		if err != nil {
			a.fail(w, err)
			return
		}
		after = next - 1
	} else if after, err = strconv.ParseUint(v, 10, 64); err != nil {
		a.fail(w, model.Invalid("after should be the seq of an item"))
		return
	}

	w.Header().Set("Content-Type", "application/x-ndjson")
	w.Header().Set("Cache-Control", "no-store")
	out := http.NewResponseController(w)
	spoke := time.Now()
	send := func(data []byte) error {
		spoke = time.Now()
		_ = out.SetWriteDeadline(spoke.Add(30 * time.Second))
		_, err := w.Write(append(data, '\n'))
		return err
	}
	if out.Flush() != nil {
		return
	}
	item := func(i model.Record) error {
		data, err := json.Marshal(i)
		if err != nil {
			return err
		}
		return send(data)
	}
	if q.Get("follow") == "false" {
		err = a.items.Read(ctx, of, after, item)
	} else {
		ctx, cancel := context.WithCancel(ctx)
		defer cancel()
		go func() {
			select {
			case <-a.stopping:
				cancel()
			case <-ctx.Done():
			}
		}()
		err = a.items.Follow(ctx, of, after, item, func() error {
			if time.Since(spoke) > beat {
				if err := send(nil); err != nil {
					return err
				}
			}
			return out.Flush()
		})
	}
	// The client goes on after the last one it has.
	if err != nil && ctx.Err() == nil {
		a.Log.Debug("stream items", "error", err)
	}
}
