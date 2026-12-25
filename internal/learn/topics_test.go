package learn

import (
	"fmt"
	"testing"

	"github.com/rangertaha/scratchy/internal/topics"
)

func TestSiteTopics(t *testing.T) {
	var items []Item
	add := func(n int, path string, values map[string]any) {
		for range n {
			items = append(items, Item{URL: fmt.Sprintf("https://www.n.example/%s/story-%d", path, len(items)), Values: values})
		}
	}
	add(10, "sport", map[string]any{"section": "Sports"}) // named twice, counted once
	add(6, "x", map[string]any{"topics": []any{"Tennis", "Wimbledon"}})
	add(2, "health", nil) // too few
	add(22, "news", nil)
	got := SiteTopics(items, topics.IPTC())["n.example"]
	if len(got) != 2 || got[0].Share != 0.25 || got[1].Share != 0.15 {
		t.Errorf("topics %+v", got)
	}
}
