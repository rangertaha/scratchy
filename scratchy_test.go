package scratchy_test

import (
	"context"
	"testing"

	"github.com/rangertaha/scratchy"
)

func Example() {
	scratchy.OnItem.Register("priced", func(*scratchy.Middleware) (func(scratchy.ItemHandler) scratchy.ItemHandler, error) {
		return func(next scratchy.ItemHandler) scratchy.ItemHandler {
			return func(ctx context.Context, i *scratchy.Item) (struct{}, error) {
				if i.Values["price"] == nil {
					return struct{}{}, scratchy.Ignore("no price")
				}
				return next(ctx, i)
			}
		}, nil
	})
	// scratchy.Main()
}

// TestRegister has a middleware from outside used by its block, and drop an item.
func TestRegister(t *testing.T) {
	Example()
	stored := 0
	h, err := scratchy.OnItem.Wrap([]*scratchy.Middleware{{Stage: "pipeline", Name: "priced"}},
		func(context.Context, *scratchy.Item) (struct{}, error) { stored++; return struct{}{}, nil })
	if err != nil {
		t.Fatal(err)
	}
	if _, err := h(t.Context(), &scratchy.Item{Values: map[string]any{"price": 3.5}}); err != nil || stored != 1 {
		t.Errorf("with a price: %v, %d stored", err, stored)
	}
	if _, err := h(t.Context(), &scratchy.Item{}); err == nil || stored != 1 {
		t.Errorf("without a price: %v, %d stored", err, stored)
	}
}
