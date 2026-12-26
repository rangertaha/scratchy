package standards

import (
	"slices"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

func TestStandards(t *testing.T) {
	s := All()
	if len(s.Standards) != 9 || len(s.Types) < 950 {
		t.Fatalf("%d standards with %d types", len(s.Standards), len(s.Types))
	}
	r, err := s.Type("schema:Recipe")
	if err != nil || r.Props[0].From != "Recipe" || r.Props[len(r.Props)-1].From != "Thing" {
		t.Errorf("recipe %+v, %v", r, err)
	}
	if k := s.Kinds("schema:Article"); k[0] != "Article" || !slices.Contains(k, "NewsArticle") || !slices.Contains(k, "OpinionNewsArticle") {
		t.Errorf("kinds of article: %v", k)
	}
	if k := s.Kinds("schema:Thing"); len(k) != most {
		t.Errorf("%d kinds of thing", len(k))
	}
	for _, name := range []string{"schema:Nope", "nope:Recipe", "Recipe", ""} {
		if _, err := s.Type(name); model.AsError(err).Kind != model.KindNotFound {
			t.Errorf("%q: %v", name, err)
		}
	}
	// Each type of each standard makes an item type that can be saved.
	for _, x := range s.Types {
		name := x.Standard + ":" + x.Name
		for _, p := range x.Parents {
			if _, ok := s.at[x.Standard+":"+p]; !ok {
				t.Errorf("%s builds on %s, which is not there", name, p)
			}
		}
		i, err := s.ItemType(name, false)
		if full, _ := s.Type(name); len(full.Props) == 0 {
			if err == nil { // plain values, such as schema:Text
				t.Errorf("%s has no props but makes a type", name)
			}
			continue
		}
		if err != nil {
			t.Errorf("%s: %v", name, err)
			continue
		}
		if back, err := model.DecodeTypes("t.hcl", model.EncodeType(i)); err != nil || len(back) != 1 || len(back[0].Props) != len(i.Props) {
			t.Errorf("%s: %v", name, err)
		}
	}
	if e, err := s.Extractor("schema:Hotel"); err != nil || e.Name != "schema:Hotel" || len(e.Props) == 0 || len(e.Props[0].Selectors) == 0 {
		t.Errorf("hotel %+v, %v", e, err)
	}
	// What the types that come with scratchy say of a standard has to be there.
	types, err := model.FirstTypes()
	if err != nil {
		t.Fatal(err)
	}
	for _, i := range types {
		if _, _, err := s.For(i); err != nil {
			t.Error(err)
		}
		if i.Standard == "" {
			continue
		}
		if _, err := s.Type(i.Standard); err != nil {
			t.Errorf("type %s: %v", i.Name, err)
		}
	}
	bad := model.ItemType{Name: "x", Standard: "schema:Hotel", Props: []model.TypeProp{{Name: "a", Keys: []string{"nmae"}}}}
	if _, _, err := s.For(bad); err == nil || !strings.Contains(err.Error(), "nmae") {
		t.Errorf("a key there is not: %v", err)
	}
}

// The types that a built-in extractor is named after are read by it.
func TestBuiltinNames(t *testing.T) {
	for name, want := range map[string]string{"schema:Article": "article", "schema:Person": "person", "schema:Comment": "comment"} {
		if e, err := All().Extractor(name); err != nil || e.Name != name || e.Extends != want {
			t.Errorf("%s: %+v, %v", name, e, err)
		}
	}
	job, err := model.DecodeSpec("t", []byte("job \"t\" {\n start_urls = [\"https://a.test/\"]\n rule {\n extractor = \"schema:Article\"\n }\n}"))
	if err != nil {
		t.Fatal(err)
	}
	l, err := Library(&job)
	if err != nil {
		t.Fatal(err)
	}
	if err := job.Resolve(l); err != nil {
		t.Fatal(err)
	}
}
