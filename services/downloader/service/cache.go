package service

import (
	"bytes"
	"context"
	"encoding/json"
	"time"

	"github.com/rangertaha/scratchy/pkg/bus"
	"github.com/rangertaha/scratchy/pkg/files"
)

// sharedMax is the largest page kept in the cache the instances share.
const sharedMax = 256 << 10

type page struct {
	URL         string    `json:"url"`
	ContentType string    `json:"content_type"`
	FetchedAt   time.Time `json:"fetched_at"`
	Size        int       `json:"size"`
	Body        []byte    `json:"body"` // compressed
}

// cache keeps pages in two tiers: small ones in a NATS bucket every
// downloader reads, larger ones in the file store.
type cache struct {
	b     *bus.Bus
	files *files.Store
}

func cacheKey(fp string) string { return "cache/" + fp[:2] + "/" + fp + ".json" }

func (c cache) get(ctx context.Context, fp string, ttl time.Duration) (page, bool) {
	var p page
	ok, err := c.b.GetJSON(ctx, bus.PagesBucket, fp, &p)
	if err == nil && ok && time.Since(p.FetchedAt) < ttl {
		return p, true
	}
	p = page{}
	data, err := c.files.Read(ctx, cacheKey(fp))
	if err != nil || json.Unmarshal(data, &p) != nil || time.Since(p.FetchedAt) >= ttl {
		return page{}, false
	}
	return p, true
}

func (c cache) put(ctx context.Context, fp string, p page, ttl time.Duration) error {
	// The bucket refuses pages when it is full, and forgets them after
	// bus.PagesTTL; the file store takes what does not fit.
	if len(p.Body) <= sharedMax && ttl <= bus.PagesTTL && c.b.PutJSON(ctx, bus.PagesBucket, fp, p) == nil {
		return nil
	}
	data, err := json.Marshal(p)
	if err != nil {
		return err
	}
	return c.files.Write(ctx, cacheKey(fp), "application/json", bytes.NewReader(data))
}
