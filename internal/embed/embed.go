// Package embed turns texts into vectors, so that what is alike can be found.
// Each embedder is an embedding block of its own; Register adds another.
package embed

import (
	"context"
	"errors"
	"fmt"
	"maps"
	"math"
	"slices"
	"strings"
	"unicode"

	"github.com/rangertaha/scratchy/internal/config"
)

// Embedder makes vectors. Those of one name can be compared, others not.
type Embedder interface {
	// Name says which model it is.
	Name() string
	// Embed returns a vector of unit length for each text, or nil for one
	// that says nothing. query is set for what is searched for.
	Embed(ctx context.Context, texts []string, query bool) ([][]float32, error)
}

// Off as the label of the block means no vectors.
const Off = "off"

// ErrRejected is for texts the model will never take.
var ErrRejected = errors.New("the model refused the text")

var embedders = map[string]func(*config.Backend) (Embedder, error){
	Off: func(*config.Backend) (Embedder, error) { return nil, nil },
}

// Register adds an embedder under the label of its block. Call it before Open,
// as from an init function.
func Register(name string, open func(*config.Backend) (Embedder, error)) { embedders[name] = open }

// Open returns the embedder that cfg names, or nil when it is off.
func Open(cfg *config.Backend) (Embedder, error) {
	open := embedders[cfg.Type]
	if open == nil {
		return nil, fmt.Errorf("embedding %q: the embedders are %s", cfg.Type, strings.Join(slices.Sorted(maps.Keys(embedders)), ", "))
	}
	e, err := open(cfg)
	if err != nil {
		return nil, fmt.Errorf("embedding %q: %w", cfg.Type, err)
	}
	return e, nil
}

// Unit scales a vector to length one. It returns nil for one without a
// direction.
func Unit(v []float32) []float32 {
	sum := 0.0
	for _, x := range v {
		sum += float64(x) * float64(x)
	}
	if sum == 0 || math.IsNaN(sum) || math.IsInf(sum, 0) {
		return nil
	}
	n := float32(1 / math.Sqrt(sum))
	out := make([]float32, len(v))
	for i, x := range v {
		out[i] = x * n
	}
	return out
}

// Dot is the cosine of two vectors of unit length.
func Dot(a, b []float32) float32 {
	if len(a) != len(b) {
		return 0
	}
	var s float32
	for i, x := range a {
		s += x * b[i]
	}
	return s
}

// seedItems is how many items weigh as much as what a person wrote of a site.
const seedItems = 20

// Blend is a site's vector: what was written about it, and the more items there
// are the more what it publishes.
func Blend(seed []float32, items [][]float32) []float32 {
	var sum []float32
	for _, v := range items {
		if sum == nil {
			sum = make([]float32, len(v))
		}
		if len(v) != len(sum) {
			continue
		}
		for i, x := range v {
			sum[i] += x
		}
	}
	middle := Unit(sum)
	if middle == nil {
		return Unit(seed)
	}
	if len(seed) != len(middle) {
		return middle
	}
	w := float32(seedItems) / float32(seedItems+len(items))
	for i := range middle {
		middle[i] = w*seed[i] + (1-w)*middle[i]
	}
	return Unit(middle)
}

// maxText is how much of an item is read, in characters.
const maxText = 2000

var first = []string{"title", "headline", "name", "symbol", "job_title", "description", "tags", "topics", "section", "keywords", "body", "text"}

// ItemText is what an item says, the most telling first: its texts without
// links, dates and numbers.
func ItemText(values map[string]any) string {
	var out []string
	size := 0
	var add func(v any)
	add = func(v any) {
		switch v := v.(type) {
		case string:
			if v = strings.TrimSpace(v); size < maxText && says(v) {
				r := []rune(v)
				r = r[:min(len(r), maxText-size)]
				size += len(r)
				out = append(out, string(r))
			}
		case []any:
			for _, x := range v {
				add(x)
			}
		case map[string]any:
			for _, k := range slices.Sorted(maps.Keys(v)) {
				add(v[k])
			}
		}
	}
	for _, k := range first {
		add(values[k])
	}
	for _, k := range slices.Sorted(maps.Keys(values)) {
		if !slices.Contains(first, k) {
			add(values[k])
		}
	}
	return strings.Join(out, "\n")
}

func says(s string) bool {
	if strings.Contains(s, "://") && !strings.ContainsAny(s, " \n") {
		return false
	}
	letters := 0
	for _, r := range s {
		if unicode.IsLetter(r) {
			letters++
		}
	}
	return letters > 1 && letters*2 > len([]rune(s))/2
}
