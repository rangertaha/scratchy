package service

import (
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

// TestKey has the type, the extractor or the pipeline say what is stored once.
func TestKey(t *testing.T) {
	list, err := model.DecodeTypes("t", []byte(`type "price" {
  prop "symbol" {
    required = true
    unique   = true
  }
  prop "date" {
    type   = "date"
    unique = true
  }
  prop "price" {
    type     = "number"
    required = true
  }
}`))
	if err != nil {
		t.Fatal(err)
	}
	k := &kinds{list: list, read: time.Now().Add(time.Hour)}
	spec := &model.Spec{Extractors: []model.Extractor{
		{Name: "price"}, {Name: "table", ItemType: "price"}, {Name: "own", ItemType: "price", Unique: []string{"symbol"}}, {Name: "guess"},
	}}
	key := func(extractor, id string, data map[string]any) string {
		t.Helper()
		r := model.Record{ID: id, Item: extractor, Data: data}
		key, err := k.sort(t.Context(), spec, &r)
		if err != nil || r.Type != "price" {
			t.Fatalf("%s is a %q, %v", extractor, r.Type, err)
		}
		return key
	}
	day := func(d string, price float64) map[string]any {
		return map[string]any{"symbol": "EURUSD", "date": d + "T00:00:00Z", "price": price}
	}
	one := key("price", "1", day("2026-12-24", 1.07))
	if one == "1" || one != key("price", "2", day("2026-12-24", 1.08)) || one != key("table", "3", day("2026-12-24", 1.07)) {
		t.Error("items with the same symbol and date have two keys")
	}
	if one == key("price", "1", day("2026-12-25", 1.07)) {
		t.Error("another date has the same key")
	}
	if key("own", "4", day("2026-12-24", 1.07)) != "4" {
		t.Error("the extractor's own unique does not come first")
	}
	if key("guess", "5", day("2026-12-24", 1.07)) != "5" {
		t.Error("a type that was guessed decides")
	}
	if key("price", "6", map[string]any{"symbol": "EURUSD", "price": 1.0}) != "6" {
		t.Error("an item without a date has no key of its own")
	}
}
