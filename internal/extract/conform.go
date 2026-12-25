package extract

import (
	"strings"

	"github.com/rangertaha/scratchy/internal/model"
)

// Conform turns a value that someone wrote for a prop into the prop's type, or
// says what is wrong with it.
func Conform(p model.Prop, v any) (any, error) {
	kind := p.Type
	if kind == "" {
		kind = "string"
	}
	if of, ok := strings.CutPrefix(kind, "list("); ok {
		list, ok := v.([]any)
		if !ok {
			return nil, model.Invalid("%s is a %s", p.Name, kind)
		}
		out := make([]any, len(list))
		for i, x := range list {
			var err error
			if out[i], err = Conform(model.Prop{Name: p.Name, Type: strings.TrimSuffix(of, ")")}, x); err != nil {
				return nil, err
			}
		}
		return out, nil
	}
	switch v := v.(type) {
	case string:
		if kind == "string" && strings.TrimSpace(v) != "" {
			return v, nil
		}
		if kind == "number" || kind == "bool" || kind == "date" {
			if x, ok := Typed(kind, v); ok {
				return x, nil
			}
		}
	case float64:
		if kind == "number" {
			return v, nil
		}
	case bool:
		if kind == "bool" {
			return v, nil
		}
	case map[string]any:
		if holdsObjects(kind) {
			return v, nil
		}
	}
	return nil, model.Invalid("%s should be a %s, not %v", p.Name, kind, v)
}
