package service

import (
	"context"
	"time"

	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// writeEvery is how often the numbers of sites are written while a job runs.
const writeEvery = 30 * time.Second

// sites writes what a run counted on each site.
type sites struct {
	env     *micro.Env
	changed bool
	last    time.Time
}

// addSite counts an event for its site, in the report.
func addSite(r *model.Report, e jobclient.Event) {
	if e.Host == "" {
		return
	}
	var c model.SiteCounts
	switch e.Kind {
	case jobclient.Fetched:
		c.Fetches = 1
		if e.Cached {
			c.CacheHits = 1
			break
		}
		c.Bytes, c.Millis, c.MaxMillis = int64(e.Bytes), e.Millis, e.Millis
		switch e.Status / 100 {
		case 2:
			c.OK = 1
		case 3:
			c.Redirects = 1
		case 4:
			c.ClientErrors = 1
		case 5:
			c.ServerErrors = 1
		}
		if e.Status == 429 || e.Status == 503 {
			c.Throttled = 1
		}
	case jobclient.Rendered:
		c.Rendered, c.Bytes = 1, int64(e.Bytes)
	case jobclient.PageLost:
		c.Failed = 1
	case jobclient.PageSkipped:
		c.Skipped = 1
	case jobclient.Accepted:
		c.Items = 1
	case jobclient.Rejected:
		c.Rejected = 1
	default:
		return
	}
	site := weburl.Site(e.Host)
	t, ok := r.Sites[site]
	if !ok && len(r.Sites) >= maxKeys {
		site = "other"
		t = r.Sites[site]
	}
	if r.Sites == nil {
		r.Sites = map[string]model.SiteCounts{}
	}
	t.Add(c)
	r.Sites[site] = t
}

// write stores the counts of the run so far, if it is time. The crawl does not
// wait for them: what cannot be written now is written the next time.
func (s *sites) write(ctx context.Context, counts map[string]model.SiteCounts, now bool) {
	if !s.changed || (!now && time.Since(s.last) < writeEvery) {
		return
	}
	s.last = time.Now()
	if err := storeclient.New(s.env.Bus).Measure(ctx, counts); err != nil && ctx.Err() == nil {
		s.env.Log.Warn("write the numbers of sites", "error", err)
		return
	}
	s.changed = false
}
