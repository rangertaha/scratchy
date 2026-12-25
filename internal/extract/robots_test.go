package extract

import (
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

func TestMetaRobots(t *testing.T) {
	s, err := model.ParseSpec("a", []byte("job \"a\" {\nstart_urls = [\"https://münchen.example/\"]\n}"))
	if err != nil {
		t.Fatal(err)
	}
	r, err := Compile(&s)
	if err != nil {
		t.Fatal(err)
	}
	for content, links := range map[string]int{
		"index, follow, max-image-preview:none": 1, "noindex": 1, "index,NoFollow": 0, "none": 0,
	} {
		f, err := r.HTML("https://xn--mnchen-3ya.example/", "text/html", []byte(`<meta name="robots" content="`+content+`"><a href="https://münchen.example/x">x</a>`))
		if err != nil || len(f.Links) != links {
			t.Errorf("%s: %d links, want %d (%v)", content, len(f.Links), links, err)
		}
	}
}
