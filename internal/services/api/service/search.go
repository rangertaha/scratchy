package service

import (
	"io"
	"net/http"
	"strings"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
	"github.com/rangertaha/scratchy/internal/standards"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// vector is what a text is compared by.
func (a *api) vector(r *http.Request, text string) ([]float32, error) {
	if a.Embed == nil {
		return nil, model.Invalid("vectors are off: scratchy.hcl has embedding \"off\"")
	}
	if text == "" || len(text) > 8000 {
		return nil, model.Invalid("give a text of at most 8000 bytes")
	}
	v, err := a.Embed.Embed(r.Context(), []string{text}, true)
	if err != nil {
		return nil, err
	}
	if v[0] == nil {
		return nil, model.Invalid("there are no words in %q", text)
	}
	return v[0], nil
}

// urlPatterns finds the kinds of URL on other sites that are like one, with
// what their pages gave.
func (a *api) urlPatterns(r *http.Request) (any, error) {
	limit, err := number(r, "limit", 10, 100)
	if err != nil {
		return nil, err
	}
	raw := r.URL.Query().Get("url")
	v, err := a.vector(r, weburl.URLText(raw))
	if err != nil {
		return nil, err
	}
	return a.db.SimilarPatterns(r.Context(), storeclient.Near{Model: a.Embed.Name(), Vector: v, Domain: weburl.Site(weburl.Host(raw)), Limit: max(int(limit), 1)})
}

// saveTypes takes a file of type blocks.
func (a *api) saveTypes(r *http.Request) (any, error) {
	by, err := author(r)
	if err != nil {
		return nil, err
	}
	src, err := io.ReadAll(http.MaxBytesReader(nil, r.Body, 1<<20))
	if err != nil {
		return nil, model.Invalid("read the types: %v", err)
	}
	l, err := model.DecodeTypes(r.URL.Query().Get("file"), src)
	if err != nil {
		return nil, err
	}
	if err := a.db.SaveTypes(r.Context(), l, by); err != nil {
		return nil, err
	}
	return a.types(r)
}

// standardType returns a type of a standard with all its props and as an item
// type.
func (a *api) standardType(r *http.Request) (any, error) {
	name := r.PathValue("standard") + ":" + r.PathValue("type")
	t, err := standards.All().Type(name)
	if err != nil {
		return nil, err
	}
	as, err := standards.All().ItemType(name, r.URL.Query().Get("all") != "")
	if err != nil {
		return nil, err
	}
	return apiclient.StandardType{StandardType: t, ItemType: as, Source: string(model.EncodeType(as))}, nil
}

// draft makes a job from item types.
func (a *api) draft(r *http.Request) (any, error) {
	q := r.URL.Query()
	var types []model.ItemType
	for _, name := range q["type"] {
		var t model.ItemType
		var err error
		if strings.Contains(name, ":") {
			t, err = standards.All().ItemType(name, false)
			t.Name = name
		} else {
			t, err = a.db.Type(r.Context(), name)
		}
		if err != nil {
			return nil, err
		}
		types = append(types, t)
	}
	d, err := model.Draft(q.Get("name"), q["url"], types)
	if err != nil {
		return nil, err
	}
	_, err = extract.Check("draft.hcl", []byte(d.Source), a.shared(r))
	return d, err
}
