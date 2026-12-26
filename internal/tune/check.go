package tune

import (
	"cmp"
	"encoding/json"
	"fmt"
	"maps"
	"math"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

const (
	toJudge  = 5 // items or pages to judge by
	examples = 3
)

// Diagnose says what is wrong with a job by its run and some of the run's items.
func Diagnose(spec model.Spec, shared func(*model.Spec) (model.Library, error), run model.JobView, items []model.Record, types []model.ItemType) ([]model.Finding, error) {
	full, err := clone(spec)
	if err != nil {
		return nil, err
	}
	if err := extract.Complete(&full, shared); err != nil {
		return []model.Finding{{Severity: model.Broken, Problem: "the job cannot run: " + model.AsError(err).Message, Fix: "Correct the spec and save it."}}, nil
	}
	d := diagnosis{full: full, report: cmp.Or(run.Report, &model.Report{}), items: items}
	d.run(run)
	d.site()
	d.chances(run.Stats)
	for _, name := range d.used() {
		d.extractor(name, &spec, types)
	}
	d.waste()
	slices.SortStableFunc(d.found, func(a, b model.Finding) int { return cmp.Compare(a.Severity, b.Severity) })
	return d.found, nil
}

type diagnosis struct {
	full   model.Spec
	report *model.Report
	items  []model.Record
	found  []model.Finding
}

func (d *diagnosis) add(f model.Finding) { d.found = append(d.found, f) }

func (d *diagnosis) run(v model.JobView) {
	if v.State == model.Failed || v.State == model.Paused || v.State == model.Cancelled {
		d.add(model.Finding{Severity: model.Broken, Problem: strings.TrimSuffix(fmt.Sprintf("the run is %s: %s", v.State, v.Reason), ": "), Fix: "See the other findings for the cause."})
	}
}

// chances is about rules whose pages give items more or less often than they say.
func (d *diagnosis) chances(s *model.Stats) {
	if s == nil {
		return
	}
	for _, r := range s.Rules {
		if r.Rule >= len(d.full.Rules) || d.full.Rules[r.Rule].Chance == nil || r.Pages < 2*toJudge {
			continue
		}
		said, got := *d.full.Rules[r.Rule].Chance, float64(r.Gave)/float64(r.Pages)
		if math.Abs(said-got) < 0.25 {
			continue
		}
		name := cmp.Or(r.ID, fmt.Sprintf("rule[%d]", r.Rule))
		d.add(model.Finding{Severity: model.Warning, Problem: fmt.Sprintf("%d of %d pages of rule %s gave an item, and its chance is %v", r.Gave, r.Pages, name, said),
			Fix: fmt.Sprintf("Set chance = %v in the rule, so that the next run starts from there.", r.Chance)})
	}
}

// site is about pages that were not read.
func (d *diagnosis) site() {
	r := d.report
	refused, missing := r.Statuses["403"]+r.Statuses["401"]+r.Statuses["429"], r.Statuses["404"]+r.Statuses["410"]
	share := func(n int) bool { return n > 0 && 5*n >= r.Fetches }
	if share(refused) {
		d.add(model.Finding{Severity: model.Broken, Problem: fmt.Sprintf("the site refused %d of %d pages (401, 403 or 429)", refused, r.Fetches),
			Fix: "Set a longer delay and a lower concurrency. If it still refuses, the site does not want to be crawled: tell the user, and don't look for a way around it."})
	}
	if share(missing) {
		d.add(model.Finding{Severity: model.Warning, Problem: fmt.Sprintf("%d of %d pages do not exist", missing, r.Fetches), Fix: "Correct the start URLs, or deny the kind of URL that is gone."})
	}
	if n := r.Skips["robots.txt"]; n > 0 && 5*n >= r.Fetches+n {
		d.add(model.Finding{Severity: model.Warning, Problem: fmt.Sprintf("robots.txt forbids %d pages", n), Fix: "Deny these URLs, or start from pages that are allowed. Leave obey_robots on."})
	}
	for _, why := range slices.Sorted(maps.Keys(r.Skips)) {
		if to, ok := strings.CutPrefix(why, "redirects to "); ok && share(r.Skips[why]) {
			d.add(model.Finding{Severity: model.Warning, Problem: fmt.Sprintf("%d pages redirect to %s, which is not one of the job's domains", r.Skips[why], to), Fix: "If the site has moved there, change domains and start_urls. If it is a login page, the site cannot be crawled."})
		}
	}
	if n := r.Skips["no rule applies"]; n >= toJudge && 5*n >= r.Fetches {
		d.add(model.Finding{Severity: model.Warning, Problem: fmt.Sprintf("no rule applies to %d pages that were fetched", n), Fix: "Check the rules' content_types and the patterns for the start URLs."})
	}
	for _, e := range slices.Sorted(maps.Keys(r.Errors)) {
		if n := r.Errors[e]; !strings.HasPrefix(e, "http 4") && share(n) {
			d.add(model.Finding{Severity: model.Warning, Problem: fmt.Sprintf("%d pages were lost: %s", n, short(e)), Fix: "If the site is slow, set a longer delay. If it is an error of a spider, look at one of the pages with try_job."})
		}
	}
}

// used lists the extractors that the rules name.
func (d *diagnosis) used() (out []string) {
	for _, r := range d.full.Rules {
		if r.Status != "" && r.Status != model.Active {
			continue
		}
		for _, e := range r.Takes() {
			if !slices.Contains(out, e) {
				out = append(out, e)
			}
		}
	}
	return out
}

func (d *diagnosis) extractor(name string, own *model.Spec, types []model.ItemType) {
	it := d.report.Items[name]
	if it == nil || it.Accepted+it.Rejected == 0 {
		if d.report.Fetches == 0 {
			return
		}
		f := model.Finding{Severity: model.Broken, Extractor: name, Problem: fmt.Sprintf("nothing was extracted from %d pages", d.report.Fetches),
			Fix: "Open a page that has such an item with try_job. If the rule does not match its URL, correct allow; if no link leads to it, correct the rule for the listing pages; otherwise correct the selectors."}
		for _, s := range d.report.Shapes {
			if s.Items == 0 && len(f.Examples) < examples {
				f.Examples = append(f.Examples, s.Example)
			}
		}
		if d.extra(name, own) {
			f.Severity, f.Fix = model.Warning, "The site may have none. If a page shows one, open it with try_job and add selectors; if not, take the extractor out of the rule."
		}
		d.add(f)
		return
	}
	i := slices.IndexFunc(d.full.Extractors, func(e model.Extractor) bool { return e.Name == name })
	if i < 0 {
		return // everything on a page, whatever it is
	}
	e := &d.full.Extractors[i]
	total := it.Accepted + it.Rejected
	for _, why := range slices.Sorted(maps.Keys(it.Reasons)) {
		n, severity := it.Reasons[why], model.Warning
		if 2*n >= total {
			severity = model.Broken
		}
		if 10*n < total {
			continue
		}
		prop := strings.TrimPrefix(why, "no ")
		fix := "If the pages are such items, add a selector that finds the property. If they are not, narrow the rule's allow, or deny them."
		if has := also(it, n, prop); len(has) > 0 {
			fix += fmt.Sprintf(" Most of the dropped have %s: if that is enough to tell such an item, require it in place of %s.", strings.Join(has, ", "), prop)
		}
		d.add(model.Finding{Severity: severity, Extractor: name, Prop: prop, Problem: fmt.Sprintf("%d of %d records were dropped: %s", n, total, why),
			Examples: d.without(name), Fix: fix})
	}
	named := map[string]bool{} // what the job itself has selectors for
	for _, x := range own.Extractors {
		for _, p := range x.Props {
			named[x.Name+"\x00"+p.Name] = true
		}
	}
	for _, p := range e.Props {
		if n := it.Filled[p.Name]; named[name+"\x00"+p.Name] && !p.Required && total >= toJudge && 2*n < total {
			f := model.Finding{Severity: model.Warning, Extractor: name, Prop: p.Name, Problem: fmt.Sprintf("found in %d of %d records", n, total),
				Fix: "Look at an example page. Add or correct a selector, or drop the property if the site does not have it."}
			for _, x := range d.items {
				if _, ok := x.Data[p.Name]; !ok && x.Item == name && len(f.Examples) < examples {
					f.Examples = append(f.Examples, x.URL)
				}
			}
			d.add(f)
		}
	}
	d.absent(name, e, it.Filled, total, types)
	d.values(name, e, types)
}

// extra reports whether a shared extractor that the job takes as it is only goes along with
// others, which did find something on the pages of the same rules.
func (d *diagnosis) extra(name string, own *model.Spec) bool {
	if slices.ContainsFunc(own.Extractors, func(e model.Extractor) bool { return e.Name == name }) {
		return false
	}
	for _, r := range d.full.Rules {
		takes := r.Takes()
		if slices.Contains(takes, name) && !slices.ContainsFunc(takes, func(e string) bool { it := d.report.Items[e]; return it != nil && it.Accepted > 0 }) {
			return false
		}
	}
	return true
}

// also lists what at least four of five of the n records that lack a prop do have.
func also(it *model.ItemReport, n int, prop string) (out []string) {
	for _, p := range slices.Sorted(maps.Keys(it.Filled)) {
		// The most that can be among the other records is all of these.
		if with := it.Filled[p] - (it.Accepted + it.Rejected - n); p != prop && 5*with >= 4*n {
			out = append(out, p)
		}
	}
	return out
}

// absent is about props of the item's type that are hardly ever found, although the job
// has no selectors of its own for them.
func (d *diagnosis) absent(name string, e *model.Extractor, filled map[string]int, total int, types []model.ItemType) {
	i := slices.IndexFunc(types, func(t model.ItemType) bool { return t.Name == cmp.Or(e.ItemType, name) })
	if i < 0 || total < toJudge {
		return
	}
	var names []string
	for _, p := range types[i].Props {
		known := slices.ContainsFunc(e.Props, func(x model.Prop) bool { return x.Name == p.Name })
		told := slices.ContainsFunc(d.found, func(f model.Finding) bool { return f.Extractor == name && f.Prop == p.Name })
		if known && !told && 10*filled[p.Name] < total {
			names = append(names, p.Name)
		}
	}
	if len(names) == 0 {
		return
	}
	f := model.Finding{Severity: model.Warning, Extractor: name, Problem: "hardly ever found: " + strings.Join(names, ", "),
		Fix: "Open an example page. For each that the page shows, add a selector with review_item or in the job; leave out those it does not have."}
	for _, x := range d.items {
		if x.Item == name && len(f.Examples) < examples {
			f.Examples = append(f.Examples, x.URL)
		}
	}
	d.add(f)
}

// without lists pages that gave no record of the extractor.
func (d *diagnosis) without(name string) (out []string) {
	for _, s := range d.report.Shapes {
		if s.Items == 0 && len(out) < examples {
			out = append(out, s.Example)
		}
	}
	return out
}

// values looks at what the items say.
func (d *diagnosis) values(name string, e *model.Extractor, types []model.ItemType) {
	// What no two items have in common tells most: two articles may well be of one type.
	unique := slices.Clone(e.Unique)
	if i := slices.IndexFunc(types, func(t model.ItemType) bool { return t.Name == cmp.Or(e.ItemType, name) }); i >= 0 {
		for _, p := range types[i].Props {
			if p.Unique {
				unique = append(unique, p.Name)
			}
		}
	}
	wrong := map[string]*model.Finding{}
	count := map[string]int{}
	first := map[string]string{}
	all, differ := 0, map[string]bool{}
	for _, x := range d.items {
		if x.Item != name {
			continue
		}
		all++
		if t, ok := extract.Classify(types, e.ItemType, name, x.Data); ok {
			for _, p := range extract.Problems(t, x.Data) {
				prop := strings.TrimPrefix(p, "no ")
				prop, _, _ = strings.Cut(prop, " ")
				if wrong[prop] == nil {
					wrong[prop] = &model.Finding{Extractor: name, Prop: prop, Problem: short(p),
						Fix: "The selector takes the wrong thing, or the value needs a transform. Look at an example with try_job."}
				}
				count[prop]++
				if f := wrong[prop]; len(f.Examples) < examples {
					f.Examples = append(f.Examples, x.URL)
				}
			}
		}
		for _, p := range e.Props {
			v, ok := x.Data[p.Name]
			if !ok || len(unique) > 0 && !slices.Contains(unique, p.Name) || len(unique) == 0 && !p.Required {
				continue
			}
			b, _ := json.Marshal(v)
			if was, seen := first[p.Name]; !seen {
				first[p.Name] = string(b)
			} else if was != string(b) {
				differ[p.Name] = true
			}
		}
	}
	for _, prop := range slices.Sorted(maps.Keys(wrong)) {
		f := wrong[prop]
		f.Severity = model.Warning
		if 2*count[prop] >= all {
			f.Severity = model.Broken
		}
		f.Problem = fmt.Sprintf("wrong in %d of %d items: %s", count[prop], all, f.Problem)
		d.add(*f)
	}
	if all < toJudge {
		return
	}
	same := slices.DeleteFunc(slices.Sorted(maps.Keys(first)), func(p string) bool { return differ[p] })
	if len(unique) == 0 && len(same) < len(first) {
		return // some are alike, and others tell them apart
	}
	for _, prop := range same {
		d.add(model.Finding{Severity: model.Broken, Extractor: name, Prop: prop, Problem: fmt.Sprintf("all %d items say the same: %s", all, short(first[prop])),
			Fix: "The selector takes something that is on every page, such as the site's name. Choose one inside the item itself."})
		if len(unique) == 0 {
			return
		}
	}
}

// waste is about pages that cost time and gave nothing.
func (d *diagnosis) waste() {
	useful := 0
	for _, s := range d.report.Shapes {
		useful += s.Items
	}
	for _, s := range d.report.Shapes {
		if useful == 0 || s.Items > 0 || s.Pattern == "" || s.Pages < 2*toJudge || 5*s.Pages < d.report.Fetches {
			continue
		}
		d.add(model.Finding{Severity: model.Warning, Problem: fmt.Sprintf("%d pages like %s gave no item", s.Pages, s.Pattern), Examples: []string{s.Example},
			Fix: fmt.Sprintf("If they don't lead to items either, add %q to the rule's deny.", s.Pattern)})
	}
}

func short(s string) string {
	s = strings.Join(strings.Fields(s), " ")
	if r := []rune(s); len(r) > 160 {
		return string(r[:160]) + "…"
	}
	return s
}
