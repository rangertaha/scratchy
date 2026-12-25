package service

import (
	"encoding/json"
	"io"
	"math"
	"net/http"
	"strconv"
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

// search finds items by what they say.
func (a *api) search(r *http.Request) (any, error) {
	q := r.URL.Query()
	limit, err := number(r, "limit", 10, 100)
	if err != nil {
		return nil, err
	}
	v, err := a.vector(r, q.Get("q"))
	if err != nil {
		return nil, err
	}
	domain := q.Get("domain")
	if domain != "" {
		domain = weburl.Site(domain)
	}
	return a.db.SearchItems(r.Context(), storeclient.Near{Model: a.Embed.Name(), Vector: v, Item: q.Get("item"), Domain: domain, Limit: max(int(limit), 1)})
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

func (a *api) toReview(r *http.Request) (any, error) {
	q := r.URL.Query()
	limit, err := number(r, "limit", 20, 200)
	if err != nil {
		return nil, err
	}
	before, err := number(r, "before", 0, math.MaxInt64)
	if err != nil {
		return nil, err
	}
	f := model.ReviewFilter{Job: q.Get("job"), Domain: q.Get("domain"), Item: q.Get("item"), Before: uint64(before), Odd: q.Get("odd") == "true", Limit: max(int(limit), 1), Type: q.Get("type"), Problems: q.Get("problems") == "true"}
	if f.Domain != "" {
		f.Domain = weburl.Site(f.Domain)
	}
	if f.Odd && a.Embed == nil {
		return nil, model.Invalid("finding odd items needs vectors, which are off")
	}
	return a.db.ToReview(r.Context(), f)
}

func itemNumber(r *http.Request) (uint64, error) {
	n, err := strconv.ParseUint(r.PathValue("seq"), 10, 63)
	if err != nil {
		return 0, model.Invalid("%q is not an item's number", r.PathValue("seq"))
	}
	return n, nil
}

func (a *api) item(r *http.Request) (any, error) {
	n, err := itemNumber(r)
	if err != nil {
		return nil, err
	}
	return a.db.Item(r.Context(), n)
}

// review takes what a person or an agent says of an item.
func (a *api) review(r *http.Request) (any, error) {
	n, err := itemNumber(r)
	if err != nil {
		return nil, err
	}
	by, err := author(r)
	if err != nil {
		return nil, err
	}
	var in model.Review
	d := json.NewDecoder(http.MaxBytesReader(nil, r.Body, 4<<20))
	d.DisallowUnknownFields()
	if err := d.Decode(&in); err != nil {
		return nil, model.Invalid("read the review: %v", err)
	}
	return a.db.Review(r.Context(), n, in, by)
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
	return a.db.Types(r.Context())
}

// tagSite says which topics a site is about, and which not.
func (a *api) tagSite(r *http.Request) (any, error) {
	by, err := author(r)
	if err != nil {
		return nil, err
	}
	var t struct {
		Add    []string `json:"add"`
		Remove []string `json:"remove"`
	}
	d := json.NewDecoder(http.MaxBytesReader(nil, r.Body, 1<<20))
	d.DisallowUnknownFields()
	if err := d.Decode(&t); err != nil {
		return nil, model.Invalid("read the topics: %v", err)
	}
	if len(t.Add)+len(t.Remove) == 0 {
		return nil, model.Invalid("give topics to add or to remove")
	}
	name := weburl.Site(strings.ToLower(r.PathValue("name")))
	if err := a.db.TagSite(r.Context(), storeclient.TagSite{Site: name, Add: t.Add, Remove: t.Remove, By: by}); err != nil {
		return nil, err
	}
	return a.db.Site(r.Context(), name, 10)
}

// saveModel changes the values of a model.
func (a *api) saveModel(r *http.Request) (any, error) {
	by, err := author(r)
	if err != nil {
		return nil, err
	}
	var m model.Statistical
	d := json.NewDecoder(http.MaxBytesReader(nil, r.Body, 1<<20))
	d.DisallowUnknownFields()
	if err := d.Decode(&m); err != nil {
		return nil, model.Invalid("read the model: %v", err)
	}
	m.Name = r.PathValue("name")
	if err := a.db.SaveModel(r.Context(), m, by); err != nil {
		return nil, err
	}
	return a.db.Model(r.Context(), m.Name)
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
