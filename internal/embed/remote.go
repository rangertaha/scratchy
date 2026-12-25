package embed

import (
	"bytes"
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"strings"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
)

func init() {
	Register("ollama", func(b *config.Backend) (Embedder, error) {
		return remote(b, "ollama", "http://127.0.0.1:11434", "/api/embed")
	})
	Register("openai", func(b *config.Backend) (Embedder, error) {
		return remote(b, "openai", "https://api.openai.com/v1", "/embeddings")
	})
}

// server is a model behind HTTP: Ollama, or anything that speaks as OpenAI's
// API does.
type server struct {
	kind, url, model, key, query, document string
	size                                   int
	http                                   *http.Client
}

func remote(b *config.Backend, kind, base, path string) (Embedder, error) {
	var c struct {
		URL        string `hcl:"url,optional"`
		Model      string `hcl:"model"`
		Key        string `hcl:"key,optional"`
		Dimensions int    `hcl:"dimensions,optional"`
		// What some models want before a text, such as "query: ".
		Query    string `hcl:"query_prefix,optional"`
		Document string `hcl:"document_prefix,optional"`
	}
	if err := b.Decode(&c); err != nil {
		return nil, err
	}
	u, err := url.Parse(cmp.Or(c.URL, base))
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
		return nil, errors.New("url should be like http://127.0.0.1:11434")
	}
	return &server{
		kind: kind, url: strings.TrimSuffix(u.String(), "/") + path, model: c.Model, key: cmp.Or(os.Getenv("SCRATCHY_EMBEDDING_KEY"), c.Key),
		query: c.Query, document: c.Document, size: c.Dimensions, http: &http.Client{Timeout: time.Minute},
	}, nil
}

func (s *server) Name() string {
	n := s.kind + ":" + s.model
	if s.size > 0 {
		n += fmt.Sprintf(":%d", s.size)
	}
	if s.document != "" {
		n += ":" + s.document
	}
	return n
}

func (s *server) Embed(ctx context.Context, texts []string, query bool) ([][]float32, error) {
	out := make([][]float32, len(texts))
	var in []string
	var at []int
	for i, t := range texts {
		if t = strings.TrimSpace(t); t != "" {
			p := s.document
			if query {
				p = s.query
			}
			in, at = append(in, p+t), append(at, i)
		}
	}
	if len(in) == 0 {
		return out, nil
	}
	ask := map[string]any{"model": s.model, "input": in}
	if s.size > 0 {
		ask["dimensions"] = s.size
	}
	body, err := json.Marshal(ask)
	if err != nil {
		return nil, err
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, s.url, bytes.NewReader(body))
	if err != nil {
		return nil, err
	}
	req.Header.Set("Content-Type", "application/json")
	if s.key != "" {
		req.Header.Set("Authorization", "Bearer "+s.key)
	}
	resp, err := s.http.Do(req)
	if err != nil {
		return nil, err
	}
	defer func() { _ = resp.Body.Close() }()
	data, err := io.ReadAll(io.LimitReader(resp.Body, 64<<20))
	if err != nil {
		return nil, err
	}
	switch resp.StatusCode {
	case http.StatusOK:
	case http.StatusBadRequest, http.StatusRequestEntityTooLarge, http.StatusUnprocessableEntity:
		return nil, fmt.Errorf("%w: %s: %.200s", ErrRejected, resp.Status, data)
	default:
		return nil, fmt.Errorf("%s: %s: %.200s", s.model, resp.Status, data)
	}
	var got struct {
		Embeddings [][]float32
		Data       []struct {
			Index     int
			Embedding []float32
		}
	}
	if err := json.Unmarshal(data, &got); err != nil {
		return nil, err
	}
	if s.kind == "openai" {
		got.Embeddings = make([][]float32, len(got.Data))
		for _, d := range got.Data {
			if d.Index < 0 || d.Index >= len(got.Data) {
				return nil, errors.New("the model's answer is out of order")
			}
			got.Embeddings[d.Index] = d.Embedding
		}
	}
	if len(got.Embeddings) != len(in) {
		return nil, fmt.Errorf("asked %s for %d vectors, got %d", s.model, len(in), len(got.Embeddings))
	}
	for i, v := range got.Embeddings {
		out[at[i]] = Unit(v)
	}
	return out, nil
}
