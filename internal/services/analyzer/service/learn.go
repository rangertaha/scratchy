package service

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/learn"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/topics"
)

// maxPages is how many pages of a run are kept in memory to learn from.
const maxPages = 5000

const (
	maxItems    = 500 // of the job's, in this run and earlier ones
	maxCached   = 40  // pages from the cache, beside the samples of the run
	severalJobs = 3   // that learned the same, for it to be tried on others
	maxLessons  = 100
)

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
	db := storeclient.New(env.Bus)
	saved, err := db.SpecOf(ctx, job.ID)
	if err != nil || !saved.Found {
		return nil, err
	}
	spec := saved.Spec
	var samples []learn.Sample
	if err := env.Bus.EachOf(ctx, bus.SamplesBucket, job.ID+".*", func(data []byte) {
		var s learn.Sample
		if json.Unmarshal(data, &s) == nil && s.Unpack() {
			samples = append(samples, s)
		}
	}); err != nil {
		return nil, err
	}
	shared := func(s *model.Spec) (model.Library, error) { return db.Library(ctx, s) }
	items, err := db.ItemsOfJob(ctx, job.ID, maxItems)
	if err != nil {
		return nil, err
	}
	own, err := db.OwnTopics(ctx)
	if err != nil {
		return nil, err
	}
	if err := db.TagByItems(ctx, learn.SiteTopics(items, topics.With(own))); err != nil {
		env.Log.Warn("tag the sites of a job with their topics", "name", spec.Name, "error", err)
	}
	fixes, err := db.CorrectionsOf(ctx, job.ID, maxItems)
	if err != nil {
		return nil, err
	}
	// Only this run's pages, as older ones would tell of an older template.
	seen, err := learn.Sightings(spec, shared, samples, fixes)
	if err != nil {
		return nil, err
	}
	if len(seen) > 0 {
		if err := db.Saw(ctx, seen); err != nil {
			env.Log.Warn("remember which selectors fit", "name", spec.Name, "error", err)
		}
	}
	var urls []string
	for _, c := range fixes { // the pages that say the most
		urls = append(urls, c.URL)
	}
	for _, x := range items {
		urls = append(urls, x.URL)
	}
	samples = downloaderclient.AddCached(ctx, env.Cache, samples, urls, maxCached)
	common, err := db.Lessons(ctx, severalJobs, maxLessons)
	if err != nil {
		return nil, err
	}
	res, why := learn.Improve(spec, learn.Evidence{Shared: shared, Pages: n.pages, Samples: samples, Items: items, Common: common, Corrections: fixes})
	better, changes := res.Spec, res.Changes
	if why == nil && len(changes) > 0 {
		_, why = extract.Check(spec.Name, model.EncodeSpec(better), shared)
	}
	if why != nil {
		better, changes = spec, nil
	}
	learned := storeclient.Learned{Spec: better, Based: saved.Revision, Changed: len(changes) > 0, Lessons: res.Lessons}
	if why != nil {
		learned.Why = why.Error()
	}
	if err := db.Learned(ctx, learned); err != nil {
		if model.AsError(err).Kind == model.KindConflict {
			return nil, nil // someone is working on the job
		}
		return nil, errors.Join(why, err)
	}
	return changes, why
}
