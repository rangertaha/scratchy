package middleware

import (
	"context"
	"strings"
	"testing"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/internal/config"
)

type thing struct{ job, trail string }

func (t *thing) JobName() string { return t.job }

func blocks(t *testing.T, src string) []*config.Middleware {
	t.Helper()
	var c struct {
		Middleware []*config.Middleware `hcl:"middleware,block"`
	}
	if err := hclsimple.Decode("t.hcl", []byte(src), nil, &c); err != nil {
		t.Fatal(err)
	}
	return c.Middleware
}

func stage() *Stage[Handler[*thing, string]] {
	s := For[*thing, string]("test")
	s.Register("mark", func(b *config.Middleware) (func(Handler[*thing, string]) Handler[*thing, string], error) {
		var cfg struct {
			Text string `hcl:"text"`
		}
		if err := b.Decode(&cfg); err != nil {
			return nil, err
		}
		return func(next Handler[*thing, string]) Handler[*thing, string] {
			return func(ctx context.Context, in *thing) (string, error) {
				in.trail += cfg.Text
				out, err := next(ctx, in)
				return out + cfg.Text, err
			}
		}, nil
	})
	return s
}

func end(_ context.Context, in *thing) (string, error) { return in.trail + "|", nil }

func TestOrder(t *testing.T) {
	h, err := stage().Wrap(blocks(t, `
middleware "test" "mark" {
  text = "c"
}
middleware "test" "mark" {
  order = 900
  text  = "e"
}
middleware "test" "mark" {
  text = "d"
}
middleware "other" "mark" {
  text = "x"
}
middleware "test" "mark" {
  order = 100
  jobs  = ["news-*"]
  text  = "a"
}`), end)
	if err != nil {
		t.Fatal(err)
	}
	for job, want := range map[string]string{"news-uk": "acde|edca", "shop": "cde|edc"} {
		if got, err := h(t.Context(), &thing{job: job}); err != nil || got != want {
			t.Errorf("%s: %q, %v, want %q", job, got, err, want)
		}
	}
}

func TestBadBlocks(t *testing.T) {
	for src, want := range map[string]string{
		`middleware "test" "nope" {}`:                                    "there are: mark",
		`middleware "test" "mark" {}`:                                    "text",
		"middleware \"test\" \"mark\" {\ntext = \"\"\nodd = 1\n}":        "odd",
		"middleware \"test\" \"mark\" {\ntext = \"\"\njobs = [\"[\"]\n}": "not a pattern",
	} {
		if _, err := stage().Wrap(blocks(t, src), end); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v, want it to mention %q", src, err, want)
		}
	}
}
