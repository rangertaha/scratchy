package tune

import (
	"fmt"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

func TestVotes(t *testing.T) {
	css := func(value string, chance ...float64) model.Step {
		s := model.Step{Kind: "css", Value: value}
		if len(chance) > 0 {
			s.Chance = &chance[0]
		}
		return s
	}
	var pages []Sample
	for i := range 12 {
		pages = append(pages, Sample{URL: fmt.Sprintf("https://s.example/a/%d", i), ContentType: "text/html",
			Body: fmt.Appendf(nil, "<title>Story %d</title><h1>The Site</h1><h2>Story %d</h2><h3>Story %d</h3><i>Ad %d</i>", i, i, i, i)})
	}
	shared := func(*model.Spec) (model.Library, error) { return model.Library{}, nil }
	for _, x := range []struct {
		selectors []model.Step
		want      []string
	}{
		{[]model.Step{css("h1"), css("h2"), css("h3")}, []string{"css h1 was right on 0 of 12 pages"}}, // the same on every page
		{[]model.Step{css("i", 0.9), css("h2", 0.9), css("h3", 0.9)}, []string{"css i was right on 0 of 12 pages"}},
		{[]model.Step{css("h2", 0.1), css("h3", 0.9), css("title", 0.9)}, []string{"css h2 was right on 12 of 12 pages"}},
		{[]model.Step{css("h2", 0.9), css("h3")}, nil},
		{[]model.Step{css("h1")}, nil},
	} {
		spec := model.Spec{Name: "s", StartURLs: []string{"https://s.example/"}, Rules: []model.Rule{{Extractors: []string{"story"}}},
			Extractors: []model.Extractor{{Name: "story", Props: []model.Prop{{Name: "title", Selectors: x.selectors}}}}}
		found, err := Votes(spec, shared, pages)
		if err != nil || len(found) != len(x.want) {
			t.Errorf("%v: %v %+v", x.want, err, found)
			continue
		}
		for i, f := range found {
			if !strings.HasPrefix(f.Problem, x.want[i]) || f.Fix == "" {
				t.Errorf("got %q, want %q", f.Problem, x.want[i])
			}
		}
	}
}
