package service

import (
	"bytes"
	"context"
	"encoding/json"
	"regexp"
	"time"

	"github.com/rangertaha/scratchy/pkg/files"
)

type page struct {
	URL         string    `json:"url"`
	ContentType string    `json:"content_type"`
	FetchedAt   time.Time `json:"fetched_at"`
	Size        int       `json:"size"`
	Body        []byte    `json:"body"` // compressed
}

// cache keeps pages in files, in a local folder unless the settings say
// otherwise.
type cache struct{ files *files.Store }

func cacheKey(fp string) string { return fp[:2] + "/" + fp + ".json" }

var cacheFile = regexp.MustCompile(`^[0-9a-f]{2}/[0-9a-f]+\.json$`)

func (c cache) get(ctx context.Context, fp string, ttl time.Duration) (page, bool) {
	var p page
	data, err := c.files.Read(ctx, cacheKey(fp))
	if err != nil || json.Unmarshal(data, &p) != nil || time.Since(p.FetchedAt) >= ttl {
		return page{}, false
	}
	return p, true
}

func (c cache) put(ctx context.Context, fp string, p page, ttl time.Duration) error {
	data, err := json.Marshal(p)
	if err != nil {
		return err
	}
	return c.files.WriteFor(ctx, cacheKey(fp), "application/json", bytes.NewReader(data), ttl)
}

// sweep deletes pages that are out of date, now and every hour.
func (s *downloader) sweep(ctx context.Context) {
	t := time.NewTicker(time.Hour)
	defer t.Stop()
	for {
		n, err := s.cache.files.Sweep(ctx, cacheFile)
		if err != nil && ctx.Err() == nil {
			s.Log.Warn("clean the page cache", "error", err)
		}
		if n > 0 {
			s.Log.Info("page cache cleaned", "deleted", n)
		}
		select {
		case <-ctx.Done():
			return
		case <-t.C:
		}
	}
}
