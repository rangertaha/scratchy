package tune

import (
	"fmt"
	"math"
	"slices"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

// even is the chance of a selector that has none.
const even = 0.5

// Votes compares the selectors a job adds to its extractors with the others of the same
// property, and says which should have another chance. One is right on a page where most
// of the others agree with it, or where no other finds anything; what it says on most
// pages, such as the name of the site, is not about any of them.
func Votes(spec model.Spec, shared func(*model.Spec) (model.Library, error), pages []Sample) ([]model.Finding, error) {
	if len(pages) < 2*toJudge || !slices.ContainsFunc(spec.Extractors, func(e model.Extractor) bool {
		return slices.ContainsFunc(e.Props, func(p model.Prop) bool { return len(p.Selectors) > 0 })
	}) {
		return nil, nil
	}
	l := &tuner{shared: shared, spec: spec}
	_, rules, err := l.compile(spec)
	if err != nil {
		return nil, err
	}
	var out []model.Finding
	for _, e := range spec.Extractors {
		var ballots [][]extract.Vote
		for _, s := range pages {
			if v, err := rules.Votes(e.Name, s.URL, s.ContentType, s.Body); err == nil && len(v) > 0 {
				ballots = append(ballots, v)
			}
		}
		for _, p := range e.Props {
			out = append(out, judge(e.Name, p, ballots)...)
		}
	}
	return out, nil
}

// judge is about the selectors a job has for one property.
func judge(name string, p model.Prop, ballots [][]extract.Vote) (out []model.Finding) {
	if len(ballots) == 0 {
		return nil
	}
	type tally struct {
		right, pages int
		said         map[string]int
	}
	count := make([]tally, len(ballots[0]))
	for i := range count {
		count[i].said = map[string]int{}
	}
	for _, b := range ballots {
		for i, v := range b {
			if v.Prop == p.Name && v.Says != "" {
				count[i].said[v.Says]++
			}
		}
	}
	for _, b := range ballots {
		says := map[string]int{}
		all := 0
		for i, v := range b {
			if v.Prop == p.Name && v.Says != "" && 2*count[i].said[v.Says] <= len(ballots) {
				says[v.Says]++
				all++
			}
		}
		if all == 0 {
			continue
		}
		for i, v := range b {
			if v.Prop != p.Name {
				continue
			}
			count[i].pages++
			if v.Says != "" && 2*count[i].said[v.Says] <= len(ballots) && (all == 1 || 2*(says[v.Says]-1) >= all-1) {
				count[i].right++
			}
		}
	}
	for _, s := range p.Selectors {
		i := slices.IndexFunc(ballots[0], func(v extract.Vote) bool { return v.Prop == p.Name && v.Kind == s.Kind && v.Value == s.Value })
		if i < 0 || count[i].pages < 2*toJudge {
			continue
		}
		said, got := even, float64(count[i].right)/float64(count[i].pages)
		if s.Chance != nil {
			said = *s.Chance
		}
		if got = math.Round(got*10) / 10; math.Abs(said-got) < 0.25 || s.Chance == nil && got > said {
			continue
		}
		out = append(out, model.Finding{Severity: model.Warning, Extractor: name, Prop: p.Name,
			Problem: fmt.Sprintf("%s %s was right on %d of %d pages, by what the other selectors say, and its chance is %v", s.Kind, short(s.Value), count[i].right, count[i].pages, said),
			Fix:     fmt.Sprintf("Look at a page with try_job. If the others are right, set chance = %v in the selector.", got)})
	}
	return out
}
