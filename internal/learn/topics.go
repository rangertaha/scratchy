package learn

import (
	"cmp"
	"net/url"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/topics"
	"github.com/rangertaha/scratchy/internal/weburl"
)

const (
	named     = 3    // items that have to name a topic
	namedPart = 0.05 // of the site's items
	mostNamed = 15
)

// about are the props in which pages say what they are about.
var about = []string{"section", "topics", "topic", "category", "categories", "tags", "keywords"}

// SiteTopics tells what sites are about by the topics that their items name, in
// their props or as the first part of the URL.
func SiteTopics(items []Item) map[string][]model.SiteTopic {
	list := topics.IPTC()
	total, count := map[string]int{}, map[string]map[string]int{}
	for _, it := range items {
		site := weburl.Site(weburl.Host(it.URL))
		if site == "" {
			continue
		}
		total[site]++
		var texts []string
		for _, p := range about {
			switch v := it.Values[p].(type) {
			case string:
				texts = append(texts, strings.Split(v, ",")...)
				texts = append(texts, v)
			case []any:
				for _, x := range v {
					if t, ok := x.(string); ok {
						texts = append(texts, t)
					}
				}
			}
		}
		if u, err := url.Parse(it.URL); err == nil {
			if first, rest, _ := strings.Cut(strings.Trim(u.Path, "/"), "/"); rest != "" {
				texts = append(texts, first)
			}
		}
		seen := map[string]bool{}
		for _, t := range texts {
			if x, ok := list.Find(t); ok && !seen[x.Code] {
				seen[x.Code] = true
				if count[site] == nil {
					count[site] = map[string]int{}
				}
				count[site][x.Code]++
			}
		}
	}
	out := map[string][]model.SiteTopic{}
	for site, n := range total {
		out[site] = []model.SiteTopic{} // a site whose items name nothing any more
		for code, c := range count[site] {
			if share := float64(c) / float64(n); c >= named && share >= namedPart {
				out[site] = append(out[site], model.SiteTopic{Code: code, Share: share})
			}
		}
		slices.SortFunc(out[site], func(a, b model.SiteTopic) int {
			return cmp.Or(cmp.Compare(b.Share, a.Share), cmp.Compare(a.Code, b.Code))
		})
		out[site] = out[site][:min(len(out[site]), mostNamed)]
	}
	return out
}
