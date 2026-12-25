package embed

import (
	"context"
	"hash/fnv"
	"math"
	"strings"
	"unicode"

	"github.com/rangertaha/scratchy/internal/config"
)

func init() {
	Register("builtin", func(b *config.Backend) (Embedder, error) { return builtin{}, b.Decode(&struct{}{}) })
}

// builtin needs no model: it counts words and parts of words, each at a place
// its hash gives. Texts are alike when they share words, not when they mean the
// same in others.
type builtin struct{}

const builtinSize = 384

func (builtin) Name() string { return "builtin-1" }

func (builtin) Embed(_ context.Context, texts []string, _ bool) ([][]float32, error) {
	out := make([][]float32, len(texts))
	for i, t := range texts {
		out[i] = count(t)
	}
	return out, nil
}

func count(text string) []float32 {
	counts := map[string]float64{}
	weights := map[string]float64{}
	for _, w := range strings.FieldsFunc(strings.ToLower(text), func(r rune) bool { return !unicode.IsLetter(r) && !unicode.IsDigit(r) && !unicode.IsMark(r) }) {
		r := []rune(w)
		if len(r) < 2 && r[0] < 0x2e80 {
			continue
		}
		// Short words are mostly the and of; in scripts without spaces there
		// are no short ones.
		weight := 1.0
		if len(r) <= 3 && r[0] < 0x2e80 {
			weight = 0.25
		}
		counts["w"+w]++
		weights["w"+w] = weight
		padded := []rune("<" + w + ">")
		for i := 0; i+3 <= len(padded); i++ {
			g := "g" + string(padded[i:i+3])
			counts[g]++
			weights[g] = 0.3 * weight
		}
	}
	v := make([]float32, builtinSize)
	for k, n := range counts {
		h := fnv.New64a()
		_, _ = h.Write([]byte(k))
		s := h.Sum64()
		s ^= s >> 33
		s *= 0xff51afd7ed558ccd // FNV alone leaves short keys close together
		s ^= s >> 33
		x := float32(weights[k] * (1 + math.Log(n)))
		if s>>63 == 1 {
			x = -x
		}
		v[s%builtinSize] += x
	}
	return Unit(v)
}
