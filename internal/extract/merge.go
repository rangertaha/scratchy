package extract

import (
	"encoding/json"
	"math"
	"strings"
	"unicode"
)

// fade is how much less each selector counts than the one before it when their
// values are merged. The order is the one learned for the site, if there is one.
const fade = 0.8

// said is a value with the weight of the selectors that gave it.
type said struct {
	value  any
	key    string
	weight float64
}

// merged reads all selectors and makes one value of what they give. A list has
// what any of them found. Of other values the one with the most weight behind it
// is taken, and of those that say the same the one of the best selector.
func (x prop) merged(p *page, in value) (all []any) {
	var found []said
	at := map[string]int{}
	for i, s := range x.selectors {
		weight := s.weight * math.Pow(fade, float64(i))
		for _, v := range x.tidy(p, s.find(p, in)) {
			got, ok := x.fit(v)
			if !ok {
				continue
			}
			key := gist(got)
			if n, ok := at[key]; !ok {
				at[key] = len(found)
				found = append(found, said{got, key, weight})
			} else if !x.list {
				found[n].weight += weight
			}
			if !x.list {
				break
			}
		}
	}
	if x.list {
		for _, f := range found {
			all = append(all, f.value)
		}
		return all
	}
	best, most := -1, 0.0
	for i, f := range found {
		sum := f.weight
		for _, o := range found {
			// "Lamp | The Shop" speaks for "Lamp" too, though less.
			if o.key != f.key && around(o.key, f.key) {
				sum += o.weight / 2
			}
		}
		if sum > most {
			best, most = i, sum
		}
	}
	if best < 0 {
		return nil
	}
	return []any{found[best].value}
}

// gist is what values that say the same have in common: a text's words, or the
// day of a date.
func gist(v any) string {
	t, ok := v.(string)
	if !ok {
		b, _ := json.Marshal(v)
		return string(b)
	}
	if len(t) > 10 && t[4] == '-' && t[7] == '-' && t[10] == 'T' {
		return t[:10]
	}
	words := strings.FieldsFunc(strings.ToLower(t), func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) })
	if len(words) == 0 {
		return t
	}
	return strings.Join(words, " ")
}

// around reports whether a text is another with something before or after it.
func around(long, short string) bool {
	return strings.HasPrefix(long, short+" ") || strings.HasSuffix(long, " "+short)
}
