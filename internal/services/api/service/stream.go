package service

import (
	"encoding/json"
	"net/http"
	"slices"
	"strconv"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

const (
	feedEvery = time.Second
	feedPage  = 200
	// overlap is how far back each look goes. Two exporters may store items in
	// another order than their numbers.
	overlap = 200
	// untyped is how long an item is held back until its type is known.
	untyped = 30 * time.Second
	// beat is how often a quiet stream sends an empty line, which shows both
	// sides that the other is there.
	beat = 15 * time.Second
)

// stream sends items as JSON lines as they are stored, until the client goes.
func (a *api) stream(w http.ResponseWriter, r *http.Request) {
	q := r.URL.Query()
	f := model.Feed{Jobs: q["job"], Types: q["type"], Limit: feedPage}
	ctx := r.Context()
	types, err := a.db.Types(ctx)
	if err != nil {
		a.fail(w, err)
		return
	}
	for _, t := range f.Types {
		if !slices.ContainsFunc(types, func(x model.SavedType) bool { return x.Name == t }) {
			a.fail(w, model.Errorf(model.KindNotFound, "no item type %q", t))
			return
		}
	}
	for _, j := range f.Jobs {
		if _, err := a.db.SavedJob(ctx, j); model.AsError(err).Kind == model.KindNotFound {
			_, err = a.db.Job(ctx, j)
			if err != nil {
				a.fail(w, model.Errorf(model.KindNotFound, "no job or run %q", j))
				return
			}
		} else if err != nil {
			a.fail(w, err)
			return
		}
	}
	var from uint64
	if v := q.Get("after"); v == "" {
		if from, err = a.db.Last(ctx); err != nil {
			a.fail(w, err)
			return
		}
	} else if from, err = strconv.ParseUint(v, 10, 64); err != nil {
		a.fail(w, model.Invalid("after should be the seq of an item"))
		return
	}
	follow := q.Get("follow") != "false"

	w.Header().Set("Content-Type", "application/x-ndjson")
	w.Header().Set("Cache-Control", "no-store")
	out := http.NewResponseController(w)
	send := func(data []byte) bool {
		_ = out.SetWriteDeadline(time.Now().Add(30 * time.Second))
		_, err := w.Write(append(data, '\n'))
		return err == nil
	}
	if out.Flush() != nil {
		return
	}
	sent := map[uint64]bool{}         // those within the overlap
	waiting := map[uint64]time.Time{} // for their type
	at, spoke := from, time.Now()
	for {
		f.After = from
		if at > overlap {
			f.After = max(from, at-overlap)
		}
		// Once all is read up to here, the next look need not start further back,
		// even if none of it was asked for.
		last, err := a.db.Last(ctx)
		if err != nil {
			return
		}
		full := false
		for {
			items, err := a.db.Feed(ctx, f)
			if err != nil {
				if ctx.Err() == nil {
					a.Log.Warn("stream items", "error", err)
				}
				// The client goes on after the last one it has.
				return
			}
			stop := false
			for _, i := range items {
				if i.Pending && len(f.Types) > 0 {
					since, ok := waiting[i.Seq]
					if !ok {
						since = time.Now()
						waiting[i.Seq] = since
					}
					// Those after it wait too, or a client that comes back
					// would miss it.
					if stop = time.Since(since) < untyped; stop {
						break
					}
					continue
				}
				delete(waiting, i.Seq)
				f.After, at = i.Seq, max(at, i.Seq)
				if sent[i.Seq] {
					continue
				}
				i.Pending = false
				data, err := json.Marshal(i)
				if err != nil || !send(data) {
					return
				}
				sent[i.Seq], spoke = true, time.Now()
			}
			if full = stop; stop {
				break
			}
			if len(items) == 0 {
				at = max(at, last)
				break
			}
			f.After = max(f.After, items[len(items)-1].Seq)
		}
		for seq := range sent {
			if seq+overlap < at {
				delete(sent, seq)
			}
		}
		if !follow && !full {
			return
		}
		if time.Since(spoke) > beat {
			if !send(nil) {
				return
			}
			spoke = time.Now()
		}
		if out.Flush() != nil {
			return
		}
		select {
		case <-ctx.Done():
			return
		case <-a.stopping:
			return
		case <-time.After(feedEvery):
		}
	}
}
