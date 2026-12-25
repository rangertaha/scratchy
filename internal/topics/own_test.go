package topics

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/rangertaha/scratchy/internal/model"
)

func read(t *testing.T, have []model.Topic, files ...string) ([]model.Topic, error) {
	t.Helper()
	dir := t.TempDir()
	for i, src := range files {
		if err := os.WriteFile(filepath.Join(dir, string(rune('a'+i))+".hcl"), []byte(src), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	return Read(dir, have)
}

func TestRead(t *testing.T) {
	// The child comes before its parent, which is in another file.
	own, err := read(t, nil,
		`topic "council" {
  name   = "town council"
  parent = "local-news"
}`,
		`topic "local-news" {
  name   = "local news"
  parent = "society"
  labels = { de = "Lokalnachrichten" }
}`)
	if err != nil || len(own) != 2 {
		t.Fatalf("%+v, %v", own, err)
	}
	l := With(own)
	c, ok := l.Find("Town Council")
	if !ok || c.Code != "own:council" || c.Level != 3 {
		t.Errorf("council = %+v", c)
	}
	path := l.Path(c.Code)
	if len(path) != 3 || path[0].Name != "society" || path[1].Name != "local news" {
		t.Errorf("path = %+v", path)
	}
	if x, _ := l.Find("Lokalnachrichten"); x.Code != "own:local-news" {
		t.Errorf("by its German name: %+v", x)
	}
	if n := len(l.Under(path[0].Code)) - len(IPTC().Under(path[0].Code)); n != 2 {
		t.Errorf("%d more topics under society", n)
	}
	if _, ok := IPTC().Find("local news"); ok {
		t.Error("the list of IPTC was changed")
	}
	// A later start may change a topic and build on those there are.
	again, err := read(t, own, "topic \"council\" {\n  name = \"city council\"\n  parent = \"local news\"\n}")
	if err != nil || len(again) != 1 || again[0].Name != "city council" || again[0].Level != 3 {
		t.Errorf("again = %+v, %v", again, err)
	}
}

func TestReadRefuses(t *testing.T) {
	for want, files := range map[string][]string{
		"already":                 {`topic "x" { name = "tennis" }`},
		"no topic":                {`topic "x" {` + "\n name = \"x y z\"\n parent = \"nowhere\"\n}"},
		"to put it under":         {"topic \"a\" {\n name = \"aa one\"\n parent = \"b\"\n}\ntopic \"b\" {\n name = \"bb two\"\n parent = \"a\"\n}"},
		"is in both":              {`topic "x" { name = "one of two" }`, `topic "x" { name = "two of two" }`},
		"lower-case":              {`topic "Not So" { name = "n" }`},
		"Unsupported block type":  {`job "x" {}`},
		"has no name":             {`topic "x" { name = "" }`},
		"Missing required argume": {`topic "x" {}`},
	} {
		if l, err := read(t, nil, files...); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %+v, %v", want, l, err)
		}
	}
	if l, err := Read(filepath.Join(t.TempDir(), "none"), nil); err != nil || len(l) != 0 {
		t.Errorf("no folder: %v, %v", l, err)
	}
}
