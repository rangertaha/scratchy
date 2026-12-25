package service

import (
	"bytes"
	"compress/gzip"
	"context"
	"encoding/json"
	"errors"
	"io"
	"time"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/learn"
	"github.com/rangertaha/scratchy/pkg/micro"
	"github.com/rangertaha/scratchy/pkg/model"
	analyzerclient "github.com/rangertaha/scratchy/services/analyzer/client"
)

// maxPages is how many pages of a run are kept in memory to learn from.
const maxPages = 5000

// notes are what a run showed of each page. Nothing is learned from a run
// that was not seen from its start, as after a crash: what looks useless could
// have led somewhere.
type notes struct {
	pages map[string]learn.Page
	whole bool
}

func (n *notes) add(e analyzerclient.Event) {
	if e.FP == "" || !n.whole {
		return
	}
	k := learn.Key(e.FP)
	p, ok := n.pages[k]
	if !ok && len(n.pages) >= maxPages {
		n.whole = false
		n.pages = nil
		return
	}
	switch e.Kind {
	case analyzerclient.Read:
		p.URL, p.Links = e.URL, e.Links
	case analyzerclient.Accepted:
		p.Items++
	default:
		return
	}
	n.pages[k] = p
}

// improve lets the job learn from its finished run, and returns the changes.
func improve(ctx context.Context, env *micro.Env, job model.Job, n *notes) ([]string, error) {
	defer func() { _ = env.Bus.PurgeKeys(context.WithoutCancel(ctx), bus.SamplesBucket, job.ID+".*") }()
	if job.State != model.Completed || !n.whole || !analyzerclient.Learns(env.Config, &job.Spec) {
		return nil, nil
	}
	for k, p := range n.pages {
		if p.URL == "" { // an item of a page that was not reported as read
			delete(n.pages, k)
		}
	}
	ctx, cancel := context.WithTimeout(ctx, time.Minute)
	defer cancel()
	spec, revision, ok, err := env.Store.SpecOf(ctx, job.ID)
	if err != nil || !ok {
		return nil, err
	}
	var samples []learn.Sample
	if err := env.Bus.EachOf(ctx, bus.SamplesBucket, job.ID+".*", func(data []byte) {
		var s learn.Sample
		if json.Unmarshal(data, &s) != nil {
			return
		}
		zr, err := gzip.NewReader(bytes.NewReader(s.Body))
		if err != nil {
			return
		}
		if s.Body, err = io.ReadAll(zr); err == nil {
			samples = append(samples, s)
		}
	}); err != nil {
		return nil, err
	}
	shared := func(s *model.Spec) (model.Library, error) { return env.Store.Library(ctx, s) }
	better, changes, why := learn.Improve(spec, shared, n.pages, samples)
	if why == nil && len(changes) > 0 {
		_, why = extract.Check(spec.Name, model.EncodeSpec(better), shared)
	}
	if why != nil {
		better, changes = spec, nil
	}
	if err := env.Store.Learned(ctx, better, revision, len(changes) > 0, why); err != nil {
		if model.AsError(err).Kind == model.KindConflict {
			return nil, nil // someone is working on the job
		}
		return nil, errors.Join(why, err)
	}
	return changes, why
}
