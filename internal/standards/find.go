package standards

import (
	"cmp"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/model"
)

// List returns the standards by name, with how much each has.
func (s *Set) List() []model.Standard {
	return slices.SortedFunc(slices.Values(s.Standards), func(a, b model.Standard) int { return cmp.Compare(a.Name, b.Name) })
}

// Find lists types, of one standard or of all, those with a text in their name
// or in the name of one of their own props. They come without their props.
func (s *Set) Find(standard, search string, limit int) []model.StandardType {
	search = strings.ToLower(search)
	has := func(name string) bool { return strings.Contains(strings.ToLower(name), search) }
	out := []model.StandardType{}
	for _, t := range s.Types {
		if standard != "" && t.Standard != standard {
			continue
		}
		if has(t.Name) || slices.ContainsFunc(t.Props, func(p model.StandardProp) bool { return has(p.Name) }) {
			t.Props, t.Parents = nil, slices.Sorted(slices.Values(t.Parents))
			out = append(out, t)
		}
	}
	slices.SortFunc(out, func(a, b model.StandardType) int {
		return cmp.Or(cmp.Compare(a.Standard, b.Standard), cmp.Compare(a.Name, b.Name))
	})
	return out[:min(limit, len(out))]
}
