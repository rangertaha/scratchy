// Package tune helps people and agents improve a job: it says what is wrong with a run,
// what a changed spec would give, and which selector finds the value someone saw.
package tune

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"io"
	"slices"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
)

// Page is what became of one page.
type Page struct {
	URL string
	// Items is how many of its records were accepted.
	Items int
}

// Key is short for a page's fingerprint.
func Key(fingerprint string) string { return fingerprint[:min(len(fingerprint), 16)] }

// Sample is a page as it was downloaded.
type Sample struct {
	URL         string `json:"url"`
	ContentType string `json:"content_type"`
	Body        []byte `json:"body"`
}

// Unpack decompresses the body, as it is kept.
func (s *Sample) Unpack() bool {
	zr, err := gzip.NewReader(bytes.NewReader(s.Body))
	if err != nil {
		return false
	}
	s.Body, err = io.ReadAll(zr)
	return err == nil
}

// Wants reports whether there is anything to improve in a job: it needs a rule
// with an extractor other than the one that takes everything.
func Wants(s *model.Spec) bool {
	return slices.ContainsFunc(s.Rules, func(r model.Rule) bool {
		return r.Active() && slices.ContainsFunc(r.Takes(), func(e string) bool { return e != model.EverythingExtractor })
	})
}

// Item is a record that was accepted, in this run or an earlier one.
type Item struct {
	URL, Extractor string
	Values         map[string]any
}

// Past are the items of a job for Compare.
func Past(l []model.Record) []Item {
	out := make([]Item, len(l))
	for i, r := range l {
		out[i] = Item{URL: r.URL, Extractor: r.Item, Values: r.Data}
	}
	return out
}

// Result is what came of it.
type Result struct {
	Spec model.Spec
	// Changes says in words what was changed. There may be none.
	Changes []string
}

type tuner struct {
	spec    model.Spec // as saved
	full    model.Spec // with its defaults
	rules   *extract.Rules
	changes []string
	shared  func(*model.Spec) (model.Library, error)
}

func clone(s model.Spec) (out model.Spec, err error) {
	data, err := json.Marshal(s)
	if err != nil {
		return out, err
	}
	return out, json.Unmarshal(data, &out)
}

func (l *tuner) compile(s model.Spec) (model.Spec, *extract.Rules, error) {
	full, err := clone(s)
	if err != nil {
		return full, nil, err
	}
	if err := extract.Complete(&full, l.shared); err != nil {
		return full, nil, err
	}
	r, err := extract.Compile(&full)
	return full, r, err
}

func (l *tuner) extractor(name string) *model.Extractor {
	i := slices.IndexFunc(l.full.Extractors, func(e model.Extractor) bool { return e.Name == name })
	if i < 0 {
		return nil
	}
	return &l.full.Extractors[i]
}
