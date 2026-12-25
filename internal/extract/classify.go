package extract

import (
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/model"
)

// Problems says what an item of a type lacks or has wrong. Props that the type
// does not know are fine.
func Problems(t model.ItemType, values map[string]any) (out []string) {
	for _, p := range t.Props {
		v, ok := values[p.Name]
		switch {
		case !ok && p.Required:
			out = append(out, "no "+p.Name)
		case ok:
			if _, many := v.([]any); !many && strings.HasPrefix(p.Type, "list(") {
				v = []any{v} // one will do for a list
			}
			if _, err := Conform(model.Prop{Name: p.Name, Type: p.Type}, v); err != nil {
				out = append(out, model.AsError(err).Message)
			} else if x, bad := stray(p, v); bad {
				out = append(out, p.Name+" cannot be "+x)
			}
		}
	}
	return out
}

// likeness is how much of its props an item has to share with a type.
const likeness = 0.4

// Classify finds the type of an item: what its extractor says it is, or else
// the type whose props it has. An extractor named as a type means that type.
func Classify(types []model.ItemType, declared, extractor string, values map[string]any) (t model.ItemType, ok bool) {
	for _, name := range []string{declared, extractor} {
		if i := slices.IndexFunc(types, func(t model.ItemType) bool { return t.Name == name }); i >= 0 {
			return types[i], true
		}
	}
	best := 0.0
	for _, x := range types {
		if x.Declared {
			continue
		}
		shared, whole := 0.0, true
		for _, p := range x.Props {
			v, has := values[p.Name]
			if has {
				_, err := Conform(model.Prop{Name: p.Name, Type: p.Type}, v)
				has = err == nil
			}
			if has {
				shared++
			}
			whole = whole && (has || !p.Required)
		}
		if !whole || len(values) == 0 {
			continue
		}
		// Of the item's props most should be the type's. Of two types that fit,
		// the one that asks for more is the closer.
		score := shared / float64(len(values))
		if score < likeness {
			continue
		}
		for _, p := range x.Props {
			if p.Required {
				score += 0.05
			}
		}
		if score > best {
			best, t, ok = score, x, true
		}
	}
	return t, ok
}

// stray finds a text that is none of those a prop can have.
func stray(p model.TypeProp, v any) (string, bool) {
	list, ok := v.([]any)
	if !ok {
		list = []any{v}
	}
	for _, x := range list {
		if t, ok := x.(string); ok && len(p.Values) > 0 && !slices.Contains(p.Values, t) {
			return t, true
		}
	}
	return "", false
}
