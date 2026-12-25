package service

import (
	"bytes"
	"context"
	"encoding/json"
	"regexp"
	"time"

	"github.com/rangertaha/scratchy/internal/files"
	"github.com/rangertaha/scratchy/internal/services/downloader/client"
)

// cache keeps pages in files, in a local folder unless the settings say
// otherwise.
type cache struct{ files *files.Store }

var cacheFile = regexp.MustCompile(`^[0-9a-f]{2}/[0-9a-f]+\.json$`)

func (c cache) get(ctx context.Context, fp string, ttl time.Duration) (client.Cached, bool) {
	var p client.Cached
	data, err := c.files.Read(ctx, client.CacheKey(fp))
	if err != nil || json.Unmarshal(data, &p) != nil || time.Since(p.FetchedAt) >= ttl {
		return client.Cached{}, false
	}
	return p, true
}

func (c cache) put(ctx context.Context, fp string, p client.Cached, ttl time.Duration) error {
	data, err := json.Marshal(p)
	if err != nil {
		return err
	}
	return c.files.WriteFor(ctx, client.CacheKey(fp), "application/json", bytes.NewReader(data), ttl)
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
