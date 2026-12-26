package client

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"testing"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/files"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

func TestFromCache(t *testing.T) {
	ctx := t.Context()
	cache, err := files.Open(ctx, &config.Backend{Type: "local"}, t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	put := func(fp, text string) {
		t.Helper()
		var b bytes.Buffer
		z := gzip.NewWriter(&b)
		_, _ = z.Write([]byte(text))
		_ = z.Close()
		data, _ := json.Marshal(Cached{ContentType: "text/html", Body: b.Bytes()})
		if err := cache.Write(ctx, CacheKey(fp), "application/json", bytes.NewReader(data)); err != nil {
			t.Fatal(err)
		}
	}
	const app, plain = "https://a.test/app", "https://a.test/plain"
	put(weburl.Fingerprint(app), "empty")
	put(Rendered(weburl.Fingerprint(app)), "full")
	put(weburl.Fingerprint(plain), "as sent")
	urls := []string{app, app, "https://a.test/gone", plain}
	for _, x := range []struct {
		render string
		most   int
		want   []string
	}{
		{"", 9, []string{"full", "as sent"}},
		{model.RenderAlways, 1, []string{"full"}},
		{model.RenderNever, 9, []string{"empty", "as sent"}},
	} {
		got := FromCache(ctx, cache, x.render, urls, x.most)
		if len(got) != len(x.want) {
			t.Errorf("render %q: %d pages, want %d", x.render, len(got), len(x.want))
			continue
		}
		for i, s := range got {
			if string(s.Body) != x.want[i] {
				t.Errorf("render %q: page %d is %q, want %q", x.render, i, s.Body, x.want[i])
			}
		}
	}
}
