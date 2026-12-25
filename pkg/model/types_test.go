package model

import (
	"encoding/json"
	"slices"
	"strings"
	"testing"
)

func TestTypes(t *testing.T) {
	l, err := FirstTypes()
	if err != nil || len(l) != 38 {
		t.Fatal(len(l), err)
	}
	for src, want := range map[string]string{
		"":                                "no type blocks",
		"type \"A\" {\n}":                 "lower-case",
		"type \"a\" {\n prop \"x\" {}\n}": "required",
		"type \"a\" {\n prop \"x\" {\n required = true\n type = \"money\"\n }\n}":                     "no type \"money\"",
		"type \"a\" {\n prop \"x\" {\n required = true\n type = \"number\"\n values = [\"1\"]\n }\n}": "only texts",
		"type \"a\" {\n prop \"x\" {\n required = true\n }\n prop \"x\" {}\n}":                        "twice",
	} {
		if _, err := DecodeTypes("t", []byte(src)); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%q: %v, want %q", src, err, want)
		}
	}
	data, err := json.Marshal(l[0].Schema())
	if err != nil {
		t.Fatal(err)
	}
	var got struct {
		Title      string
		Required   []string
		Properties map[string]struct {
			Type, Format, Title string
			Items               struct{ Type string }
			Order               int `json:"x-order"`
		}
	}
	if err := json.Unmarshal(data, &got); err != nil {
		t.Fatal(err)
	}
	p := got.Properties
	if got.Title != "Article" || len(got.Required) != 1 || p["published"].Format != "date-time" || p["authors"].Items.Type != "string" || p["title"].Order != 0 || p["body"].Order != 1 || p["url"].Title != "URL" {
		t.Errorf("%s", data)
	}
}

// TestBuiltinTypes has the built-in extractors agree with the types.
func TestBuiltinTypes(t *testing.T) {
	known, err := Builtins()
	if err != nil {
		t.Fatal(err)
	}
	types, err := FirstTypes()
	if err != nil {
		t.Fatal(err)
	}
	for _, x := range []struct{ item, extractor string }{{"article", "article"}, {"profile", "person"}} {
		for _, k := range types {
			if k.Name != x.item {
				continue
			}
			for _, p := range known[x.extractor].Props {
				for _, q := range k.Props {
					if p.Name == q.Name && !sameType(p.Type, q.Type) {
						t.Errorf("%s of %s is %q, and of type %s %q", p.Name, x.extractor, p.Type, x.item, q.Type)
					}
				}
			}
		}
	}
}

func TestSelectorsNameProps(t *testing.T) {
	read := func(src string) (Spec, error) {
		return ParseSpec("t", []byte("job \"t\" {\n start_urls = [\"https://a.example/\"]\n extractor \"x\" {\n"+src+"\n }\n}"))
	}
	s, err := read(`item_type = "asset"
selector {
  prop = "symbol"
  kind = "css"
  value = ".s"
}
selector {
  prop = "name"
  kind = "css"
  value = ".n"
}
selector {
  prop = "price"
  kind = "css"
  value = ".a"
}
prop "price" {
  selector {
    kind = "css"
    value = ".b"
  }
}
selector {
  prop = "sectors"
  kind = "css"
  value = ".c"
}`)
	if err != nil {
		t.Fatal(err)
	}
	p := slices.DeleteFunc(s.Extractors[0].Props, func(p Prop) bool { return p.Required })
	if len(s.Extractors[0].Props) != 4 || len(p) != 2 || p[0].Type != "number" || len(p[0].Selectors) != 2 || p[1].Name != "sectors" || p[1].Type != "list(string)" || p[1].Selectors[0].Prop != "" {
		t.Errorf("%+v", p)
	}
	one := func(attrs, typ string) string {
		return attrs + "\nprop \"price\" {\n" + typ + "\nselector {\nkind = \"css\"\nvalue = \"b\"\n}\n}"
	}
	for src, want := range map[string]string{
		"item_type = \"asset\"\nselector {\nprop = \"prize\"\nkind = \"css\"\nvalue = \"b\"\n}": `no property "prize"; it has symbol`,
		"selector {\nkind = \"css\"\nvalue = \"b\"\n}":                                          "needs prop",
		one(`item_type = "asset"`, ""):                                                          "requires symbol, which no selector fills",
		one(`item_type = "nothing"`, ""):                                                        `no item type "nothing"`,
		one(`item_type = "asset"`, `type = "string"`):                                           "leave it out",
		"prop \"a\" {\nselector {\nprop = \"b\"\nkind = \"css\"\nvalue = \"b\"\n}\n}":           "leave out their prop",
	} {
		if _, err := read(src); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s\n%v, want %q", src, err, want)
		}
	}
	// What an extractor extends may have more than the type.
	s, err = read("item_type = \"article\"\nextends = \"article\"")
	if err != nil {
		t.Fatal(err)
	}
	if i := slices.IndexFunc(s.Extractors[0].Props, func(p Prop) bool { return p.Name == "title" }); i < 0 || !s.Extractors[0].Props[i].Required {
		t.Error("the title of an article is not required")
	}

	// A shared set fills several props, and a prop takes only its own of it.
	l, err := DecodeLibrary("l", []byte(`selectors "set" {
  selector {
    prop = "title"
    kind = "css"
    value = "h1"
  }
  selector {
    prop = "published"
    kind = "css"
    value = "time"
  }
}`))
	if err != nil {
		t.Fatal(err)
	}
	l.Types, _ = FirstTypes()
	src := "job \"t\" {\n start_urls = [\"https://a.example/\"]\n extractor \"all\" {\n item_type = \"article\"\n use = [\"set\"]\n }\n extractor \"one\" {\n prop \"title\" {\n use = [\"set\"]\n }\n }\n}"
	s, err = DecodeSpec("t", []byte(src))
	if err != nil {
		t.Fatal(err)
	}
	if _, sets, _ := s.Uses(); len(sets) != 1 {
		t.Errorf("uses %v", sets)
	}
	if err := s.Resolve(l); err != nil {
		t.Fatal(err)
	}
	if err := s.Normalize(); err != nil {
		t.Fatal(err)
	}
	if a, b := s.Extractors[0].Props, s.Extractors[1].Props; len(a) != 2 || a[1].Type != "date" || len(b) != 1 || len(b[0].Selectors) != 1 || l.Selectors[0].Selectors[0].Prop != "title" {
		t.Errorf("%+v\n%+v", a, b)
	}
}

// TestExtendsItsName has a job's extractor build on the shared one of its name.
func TestExtendsItsName(t *testing.T) {
	css := []Selector{{Kind: "css", Value: "b"}}
	types, _ := FirstTypes()
	for _, item := range []string{"", "article"} {
		l := Library{Types: types, Extractors: []Extractor{{Name: "story", ItemType: item, Props: []Prop{{Name: "title", Selectors: css}}}}}
		s := Spec{Name: "t", StartURLs: []string{"https://a.example/"}, Extractors: []Extractor{{Name: "story", Extends: "story", Props: []Prop{{Name: "section", Selectors: css}}}}}
		if err := s.Resolve(l); err != nil {
			t.Fatal(err)
		}
		if err := s.Normalize(); err != nil {
			t.Fatal(err)
		}
		if e := s.Extractors[0]; len(e.Props) != 2 || e.ItemType != item {
			t.Errorf("%+v", e)
		}
	}
}
