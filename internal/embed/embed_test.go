package embed

import (
	"context"
	"encoding/json"
	"errors"
	"math"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/hashicorp/hcl/v2/hclsimple"

	"github.com/rangertaha/scratchy/internal/config"
)

func open(t *testing.T, block string) Embedder {
	t.Helper()
	var c struct {
		Embedding *config.Backend `hcl:"embedding,block"`
	}
	if err := hclsimple.Decode("t.hcl", []byte(block), nil, &c); err != nil {
		t.Fatal(err)
	}
	e, err := Open(c.Embedding)
	if err != nil {
		t.Fatal(err)
	}
	return e
}

func TestBuiltin(t *testing.T) {
	e := open(t, `embedding "builtin" {}`)
	v, err := e.Embed(t.Context(), []string{
		"Central bank raises interest rates to fight inflation",
		"Interest rates: the bank raised them again as inflation persists",
		"The striker scored twice in the cup final",
		"", "12 34", "中央银行提高利率", "中央银行再次提高利率以应对通胀",
	}, false)
	if err != nil {
		t.Fatal(err)
	}
	if v[3] != nil || math.Abs(float64(Dot(v[0], v[0]))-1) > 1e-5 {
		t.Errorf("empty = %v, itself = %v", v[3], Dot(v[0], v[0]))
	}
	if near, far := Dot(v[0], v[1]), Dot(v[0], v[2]); near < far+0.2 {
		t.Errorf("the same subject %v, another %v", near, far)
	}
	if near, far := Dot(v[5], v[6]), Dot(v[5], v[0]); near < far+0.2 {
		t.Errorf("in Chinese %v, against English %v", near, far)
	}
}

func TestRemote(t *testing.T) {
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var in struct {
			Model string
			Input []string
		}
		_ = json.NewDecoder(r.Body).Decode(&in)
		if in.Model != "m" || (r.URL.Path == "/v1/embeddings" && r.Header.Get("Authorization") != "Bearer k") {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		var list [][]float32
		var data []map[string]any
		for i, x := range in.Input {
			if strings.Contains(x, "bad") {
				w.WriteHeader(http.StatusBadRequest)
				return
			}
			v := []float32{float32(len(x)), 0, 0}
			list = append(list, v)
			data = append([]map[string]any{{"index": i, "embedding": v}}, data...) // in another order
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"embeddings": list, "data": data})
	}))
	defer srv.Close()
	for kind, path := range map[string]string{"ollama": "", "openai": "/v1"} {
		e := open(t, `embedding "`+kind+`" {
  url = "`+srv.URL+path+`"
  model = "m"
  key = "k"
  document_prefix = "passage: "
}`)
		v, err := e.Embed(t.Context(), []string{"one", "", "three"}, false)
		if err != nil || len(v) != 3 || v[0][0] != 1 || v[1] != nil || v[2] == nil {
			t.Errorf("%s: %v, %v", kind, v, err)
		}
		if _, err := e.Embed(context.Background(), []string{"bad"}, false); !errors.Is(err, ErrRejected) {
			t.Errorf("%s: %v", kind, err)
		}
	}
}

func TestBlend(t *testing.T) {
	seed, item := []float32{1, 0}, []float32{0, 1}
	if v := Blend(seed, nil); v[0] != 1 {
		t.Errorf("without items: %v", v)
	}
	few, many := make([][]float32, 2), make([][]float32, 400)
	for i := range few {
		few[i] = item
	}
	for i := range many {
		many[i] = item
	}
	if a, b := Blend(seed, few), Blend(seed, many); a[0] < a[1] || b[1] < 0.99 {
		t.Errorf("few %v, many %v", a, b)
	}
	if Blend(nil, nil) != nil || Blend(nil, few)[1] != 1 {
		t.Error("without a seed")
	}
}

func TestItemText(t *testing.T) {
	got := ItemText(map[string]any{
		"url": "https://a.example/x", "title": " Rates rise ", "published": "2026-01-02T00:00:00Z", "price": 3.5,
		"authors": []any{"Ann Lee"}, "body": strings.Repeat("word ", 1000), "maker": map[string]any{"name": "Acme"},
	})
	if !strings.HasPrefix(got, "Rates rise\nword") || strings.Contains(got, "https") || strings.Contains(got, "2026") || len(got) > maxText+10 {
		t.Errorf("%.80q %d", got, len(got))
	}
}
