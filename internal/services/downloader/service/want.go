package service

import (
	"context"
	"strings"

	"github.com/rangertaha/scratchy/internal/extract"
)

// Want says how much of a page is of use. A Downloader finds it with Wanted,
// and may give less than there is.
type Want struct {
	// Bytes is where to stop, or 0 for the whole page.
	Bytes int64
	// Any is set to cut a page of any kind, not only HTML, which is of use
	// without its end.
	Any bool
}

type wantKey struct{}

func (w Want) in(ctx context.Context) context.Context { return context.WithValue(ctx, wantKey{}, w) }

// Wanted returns what the job wants of the page that ctx is for, if a job asks.
func Wanted(ctx context.Context) (Want, bool) {
	w, ok := ctx.Value(wantKey{}).(Want)
	return w, ok
}

// text reports whether the body of a type is worth downloading: a page, or
// what may be one under another name. Images, videos, PDFs and the like are not.
func text(contentType string) bool {
	switch ct := extract.MediaType(contentType); ct {
	case "", "application/octet-stream", "application/gzip", "application/x-gzip":
		return true
	default:
		return extract.Readable(ct) != "" || strings.HasPrefix(ct, "text/") || strings.HasSuffix(ct, "json")
	}
}
