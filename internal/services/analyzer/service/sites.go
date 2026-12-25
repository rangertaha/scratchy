package service

import (
	"context"
	"time"

	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// writeEvery is how often the numbers of sites are written while a job runs. A
// crash loses those since the last time.
const writeEvery = 30 * time.Second

// sites counts what happens on each site of a run until it is written.
type sites struct {
	env    *micro.Env
	counts map[string]model.SiteCounts
	last   time.Time
}

func (s *sites) add(e analyzerclient.Event) {
	if e.Host == "" {
		return
	}
	var c model.SiteCounts
	switch e.Kind {
	case analyzerclient.Fetched:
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
	case analyzerclient.File:
		c.Files, c.Bytes = 1, int64(e.Bytes)
	case analyzerclient.Rendered:
		c.Rendered, c.Bytes = 1, int64(e.Bytes)
	case analyzerclient.PageLost:
		c.Failed = 1
	case analyzerclient.PageSkipped:
		c.Skipped = 1
	case analyzerclient.Accepted:
		c.Items = 1
	case analyzerclient.Rejected:
		c.Rejected = 1
	default:
		return
	}
	site := weburl.Site(e.Host)
	t := s.counts[site]
	t.Add(c)
	s.counts[site] = t
}

// write stores the counts, if it is time. The crawl does not wait for them: what
// cannot be written now is tried again with the next.
func (s *sites) write(ctx context.Context, now bool) {
	if len(s.counts) == 0 || (!now && time.Since(s.last) < writeEvery) {
		return
	}
	s.last = time.Now()
	if err := storeclient.New(s.env.Bus).Measure(ctx, s.counts); err != nil {
		s.env.Log.Warn("write the numbers of sites", "error", err)
		return
	}
	s.counts = map[string]model.SiteCounts{}
}
