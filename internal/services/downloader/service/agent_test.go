package service

import (
	"context"
	"net/http"
	"slices"
	"testing"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/uagent"
)

func TestRandomAgent(t *testing.T) {
	for _, c := range []struct {
		block string
		from  []string // nil for a block that is refused
	}{
		{``, uagent.Browsers()},
		{`category = "mobile"`, uagent.Mobile()},
		{`category = "recent"`, uagent.Recent()},
		{`agents = ["a", "b"]`, []string{"a", "b"}},
		{`agents = []`, nil},
		{`category = "crawlers"`, nil},
		{"agents = [\"a\"]\ncategory = \"mobile\"", nil},
	} {
		var cfg config.Config
		if err := hclsimple.Decode("t.hcl", []byte("middleware \"downloader\" \"random_user_agent\" {\n"+c.block+"\n}"), nil, &cfg); err != nil {
			t.Fatal(err)
		}
		wrap, err := randomAgent(cfg.Middleware[0])
		if (err == nil) != (c.from != nil) {
			t.Errorf("%q: %v", c.block, err)
		}
		if err != nil {
			continue
		}
		seen := map[string]bool{}
		h := wrap(func(_ context.Context, r *Request) (Response, error) {
			seen[r.Header.Get("User-Agent")] = true
			return Response{}, nil
		})
		for range 50 {
			if _, err := h(t.Context(), &Request{Header: http.Header{}}); err != nil {
				t.Fatal(err)
			}
		}
		for a := range seen {
			if !slices.Contains(c.from, a) {
				t.Errorf("%q sent %q", c.block, a)
			}
		}
		if len(seen) < 2 {
			t.Errorf("%q always sent the same", c.block)
		}
	}
}
