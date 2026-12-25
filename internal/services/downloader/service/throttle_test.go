package service

import (
	"strings"
	"testing"
	"time"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/internal/config"
)

func TestAdjust(t *testing.T) {
	const ms = time.Millisecond
	th := &throttle{least: 50 * ms, most: 2000 * ms, concurrency: 2}
	for _, c := range []struct {
		old, took time.Duration
		status    int
		crawl     time.Duration
		want      time.Duration
	}{
		{1000 * ms, 200 * ms, 200, 0, 550 * ms},          // halfway to 100ms
		{100 * ms, 1000 * ms, 200, 0, 500 * ms},          // slower at once
		{60 * ms, 10 * ms, 200, 0, 50 * ms},              // the least
		{1000 * ms, 9000 * ms, 200, 0, 2000 * ms},        // the most
		{1000 * ms, 10 * ms, 404, 0, 1000 * ms},          // an error is no reason to hurry
		{400 * ms, 10 * ms, 429, 0, 800 * ms},            // told to slow down
		{1000 * ms, 200 * ms, 200, 3000 * ms, 3000 * ms}, // robots.txt knows best
	} {
		if got := th.adjust(c.old, Response{Status: c.status, Took: c.took}, c.crawl); got != c.want {
			t.Errorf("%+v: %s", c, got)
		}
	}
}

func TestGap(t *testing.T) {
	const d = 100 * time.Millisecond
	th := &throttle{randomize: true}
	least, most := d, d
	for range 1000 {
		g := th.gap(d, 0)
		if g < d/2 || g >= d*3/2 {
			t.Fatalf("gap = %s", g)
		}
		least, most = min(least, g), max(most, g)
		if g := th.gap(d, d); g < d {
			t.Fatalf("gap = %s, less than robots.txt asks for", g)
		}
	}
	if most-least < d/2 {
		t.Errorf("gaps from %s to %s hardly vary", least, most)
	}
	if g := (&throttle{}).gap(d, 0); g != d {
		t.Errorf("fixed gap = %s", g)
	}
}

func TestThrottleSettings(t *testing.T) {
	for src, want := range map[string]string{
		"min_delay = \"1x\"":                     "min_delay",
		"min_delay = \"3s\"\nmax_delay = \"2s\"": "longer than max_delay",
		"concurrency = -1":                       "concurrency",
		"max_delay = \"24h\"":                    "at most",
	} {
		var c struct {
			M []*config.Middleware `hcl:"middleware,block"`
		}
		if err := hclsimple.Decode("t.hcl", []byte("middleware \"downloader\" \"throttle\" {\n"+src+"\n}"), nil, &c); err != nil {
			t.Fatal(err)
		}
		if _, err := newThrottle(c.M[0]); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v, want it to mention %q", src, err, want)
		}
	}
}
