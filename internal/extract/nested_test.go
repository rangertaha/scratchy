package extract

import (
	"encoding/json"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/model"
)

const thread = `job "t" {
  start_urls = ["https://a.test/"]
  extractor "thread" {
    prop "title" {
      selector {
        kind  = "css"
        value = "h1"
      }
    }
    prop "comments" {
      type = "list(object)"
      records {
        recurse = "replies"
        root {
          selector {
            kind  = "css"
            value = ".comment"
          }
        }
        prop "author" {
          required = true
          selector {
            kind  = "css"
            value = "b"
          }
        }
        prop "votes" {
          type = "number"
          selector {
            kind  = "attr"
            value = "data-votes"
          }
        }
        prop "story" {
          page = true
          selector {
            kind  = "css"
            value = "h1"
          }
        }
      }
    }
  }
}`

// props is a job whose extractor has the props.
func props(in string) string {
	return "job \"t\" {\n  start_urls = [\"https://a.test/\"]\n  extractor \"x\" {\n" + in + "\n  }\n}"
}

func run(t *testing.T, src, contentType, body string) string {
	t.Helper()
	spec, err := Resolve("t", []byte(src), none)
	if err != nil {
		t.Fatal(err)
	}
	again, err := Resolve("t", model.EncodeSpec(spec), none)
	if err != nil || !reflect.DeepEqual(again, spec) {
		t.Fatalf("written and read back it differs: %v\n%s", err, model.EncodeSpec(spec))
	}
	r, err := Compile(&spec)
	if err != nil {
		t.Fatal(err)
	}
	read := r.HTML
	if contentType == "text/xml" {
		read = r.XML
	}
	f, err := read("https://a.test/", contentType, []byte(body))
	if err != nil {
		t.Fatal(err)
	}
	if len(f.Records) == 0 {
		return ""
	}
	out, err := json.Marshal(f.Records[0].Values)
	if err != nil {
		t.Fatal(err)
	}
	return string(out)
}

func TestNested(t *testing.T) {
	ld := `<script type="application/ld+json">{"@type":"Recipe","name":"Soup","author":{"name":"Ann","age":40,"tags":["x"]},
		"comment":[{"@type":"Comment","text":"one","comment":[{"@type":"Comment","text":"two"}]},{"@type":"Comment","text":"three"}]}</script>`
	table := `<table><tr><th>Size</th><td>L</td></tr><tr><th>Colour</th><td>Red</td><td>Blue</td></tr><tr></tr></table>`
	for name, c := range map[string]struct{ src, body, want string }{
		"comments and replies": {
			thread, `<h1>S</h1><div class="comment" data-votes="3"><b>Ann</b><div class="comment"><b>Bo</b><div class="comment"><b>Cy</b></div></div>` +
				`<div class="comment">nobody</div></div><div class="comment"><b>Di</b></div>`,
			`{"comments":[{"author":"Ann","replies":[{"author":"Bo","replies":[{"author":"Cy","story":"S"}],"story":"S"}],"story":"S","votes":3},{"author":"Di","story":"S"}],"title":"S"}`,
		},
		"the same in JSON-LD": {
			props(`prop "comments" {
  type = "list(object)"
  records {
    recurse = "replies"
    root {
      selector {
        kind = "jsonld"
        value = "$..[?@['@type']=='Comment']"
      }
    }
    prop "text" {
      selector {
        kind = "jsonld"
        value = "$.text"
      }
    }
  }
}`), ld, `{"comments":[{"replies":[{"text":"two"}],"text":"one"},{"text":"three"}]}`,
		},
		"fields of each thing found": {
			props(`prop "specs" {
  type = "list(object)"
  selector {
    kind = "css"
    value = "tr"
  }
  selector {
    field = "name"
    kind = "css"
    value = "th"
  }
  selector {
    field = "value"
    kind = "css"
    value = "td"
  }
}`), table, `{"specs":[{"name":"Size","value":"L"},{"name":"Colour","value":["Red","Blue"]}]}`,
		},
		"fields paired by their order": {
			props(`prop "links" {
  type = "list(object)"
  selector {
    field = "text"
    kind = "css"
    value = "a"
  }
  selector {
    field = "to"
    kind = "attr"
    value = "a@href"
  }
}`), `<a href="/1">One</a><a href="/2">Two</a>`, `{"links":[{"text":"One","to":"/1"},{"text":"Two","to":"/2"}]}`,
		},
		"objects and dicts": {
			props(`prop "author" {
  type = "object"
  selector {
    kind = "jsonld"
    value = "$[*].author"
  }
}
prop "flat" {
  type = "dict"
  selector {
    kind = "jsonld"
    value = "$[*].author"
  }
}
prop "place" {
  type = "dict"
  selector {
    kind = "css"
    value = "p"
    then {
      kind = "regex"
      value = "(?P<city>\\w+), (?P<country>\\w+)"
    }
  }
}`), ld + `<p>Lives in Oslo, Norway</p>`,
			`{"author":{"age":40,"name":"Ann","tags":["x"]},"flat":{"age":"40","name":"Ann"},"place":{"city":"Oslo","country":"Norway"}}`,
		},
		"in XML": {
			strings.NewReplacer(`"css"`, `"xpath"`, `".comment"`, `".//c"`, `"h1"`, `"//h1"`, `"b"`, `"./b"`).Replace(thread),
			`<r><h1>S</h1><c data-votes="1"><b>A</b><c><b>B</b></c></c></r>`,
			`{"comments":[{"author":"A","replies":[{"author":"B","story":"S"}],"story":"S","votes":1}],"title":"S"}`,
		},
	} {
		kind := "text/html"
		if name == "in XML" {
			kind = "text/xml"
		}
		if got := run(t, c.src, kind, c.body); got != c.want {
			t.Errorf("%s:\n got %s\nwant %s", name, got, c.want)
		}
	}
}

// TestDeepPage has a page made to nest without end.
func TestDeepPage(t *testing.T) {
	start := time.Now()
	deep := strings.Repeat(`<div class="comment"><b>x</b>`, 400)
	if got := run(t, thread, "text/html", deep); strings.Count(got, "replies") != maxDepth-1 {
		t.Errorf("%d levels of replies", strings.Count(got, "replies"))
	}
	wide := strings.Repeat(`<div class="comment"><b>x</b></div>`, maxNested+500)
	if got := run(t, thread, "text/html", wide); strings.Count(got, "author") != maxNested {
		t.Errorf("%d records", strings.Count(got, "author"))
	}
	if d := time.Since(start); d > slower*20*time.Second {
		t.Errorf("it took %s", d)
	}
}

func TestBadNesting(t *testing.T) {
	for want, src := range map[string]string{
		"has no selectors":         strings.Replace(thread, "type = \"list(object)\"", "type = \"list(object)\"\n      selector {\n        kind = \"css\"\n        value = \"p\"\n      }", 1),
		"its type should be":       strings.Replace(thread, "list(object)", "list(string)", 1),
		"is the name of a prop":    strings.Replace(thread, "\"replies\"", "\"votes\"", 1),
		"need a root":              props("prop \"a\" {\n type = \"object\"\n records {\n prop \"b\" {\n selector {\n kind = \"css\"\n value = \"p\"\n }\n }\n }\n}"),
		"finds text":               props("prop \"a\" {\n type = \"dict\"\n selector {\n kind = \"css\"\n value = \"p\"\n }\n}"),
		"only a prop of type obje": props("prop \"a\" {\n selector {\n field = \"b\"\n kind = \"css\"\n value = \"p\"\n }\n}"),
	} {
		s, err := Resolve("t", []byte(src), none)
		if err == nil {
			_, err = Compile(&s)
		}
		if err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("got %v, want %q", err, want)
		}
	}
}

func jsonText(s string) (string, error) {
	b, err := json.Marshal(s)
	return string(b), err
}
