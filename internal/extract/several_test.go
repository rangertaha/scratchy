package extract

import (
	"slices"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

const several = `job "t" {
  start_urls = ["https://a.test/"]
  rule {
    id         = "stories"
    allow      = ["^/story/"]
    extractor  = "tag"
    extractors = ["article", "tag", "page"]
  }
  rule {
    extractors = ["article"]
  }
  extractor "tag" {
    root {
      many = true
      selector {
        kind  = "css"
        value = ".tag"
      }
    }
    prop "name" {
      selector {
        kind  = "css"
        value = "b"
      }
    }
  }
}`

func none(*model.Spec) (model.Library, error) { return model.Library{}, nil }

func TestSeveralExtractors(t *testing.T) {
	spec, err := Resolve("t", []byte(several), none)
	if err != nil {
		t.Fatal(err)
	}
	r, err := Compile(&spec)
	if err != nil {
		t.Fatal(err)
	}
	body := []byte(`<meta property="og:title" content="Story"><i class="tag"><b>One</b></i><i class="tag"><b>Two</b></i>`)
	for path, want := range map[string][]string{
		"/story/1": {"tag", "tag", "article", "page"}, // both rules name article
		"/other":   {"article"},
	} {
		f, err := r.HTML("https://a.test"+path, "text/html", body)
		if err != nil {
			t.Fatal(err)
		}
		var got []string
		for _, x := range f.Records {
			got = append(got, x.Extractor)
		}
		if !slices.Equal(got, want) {
			t.Errorf("%s gave %q, want %q", path, got, want)
		}
	}
	again, err := model.DecodeSpec("t", model.EncodeSpec(spec))
	if err != nil || !slices.Equal(again.Rules[0].Takes(), []string{"tag", "article", "page"}) {
		t.Errorf("written and read back: %q, %v", again.Rules[0].Takes(), err)
	}
	for from, to := range map[string]string{`"tag", "page"`: `"none"`, `"tag", "page"]`: `""]`} {
		if _, err := Resolve("t", []byte(strings.Replace(several, from, to, 1)), none); err == nil {
			t.Errorf("%s is taken for an extractor", to)
		}
	}
	xml := strings.Replace(several, `allow      = ["^/story/"]`, `content_types = ["xml"]`, 1)
	if s, err := Resolve("t", []byte(xml), none); err == nil {
		if _, err = Compile(&s); err == nil {
			t.Error("a rule for XML may name extractors for HTML")
		}
	}
}
