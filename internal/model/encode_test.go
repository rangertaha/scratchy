package model

import (
	"encoding/json"
	"io/fs"
	"os"
	"path/filepath"
	"testing"
)

// TestEncodeSpec writes and reads back the jobs of the repository, of which
// those in jobs/ are many: one in ten will do unless SCRATCHY_TEST_ALL is set.
func TestEncodeSpec(t *testing.T) {
	n, read := 0, 0
	for _, dir := range []string{"../../examples", "../../jobs"} {
		err := filepath.WalkDir(dir, func(path string, d fs.DirEntry, err error) error {
			if err != nil || filepath.Ext(path) != ".hcl" {
				return err
			}
			if n++; dir == "../../jobs" && n%10 != 0 && os.Getenv("SCRATCHY_TEST_ALL") == "" {
				return nil
			}
			src, err := os.ReadFile(path)
			if err != nil {
				return err
			}
			want, err := DecodeSpec(path, src)
			if err != nil {
				return err
			}
			read++
			out := EncodeSpec(want)
			got, err := DecodeSpec(path, out)
			if err != nil {
				t.Errorf("%s: %v\n%s", path, err, out)
				return nil
			}
			a, _ := json.Marshal(want)
			if same, err := DecodeSpec(path, a); err != nil {
				t.Errorf("%s as JSON: %v", path, err)
			} else if c, _ := json.Marshal(same); string(c) != string(a) {
				t.Errorf("%s: as JSON %s became %s", path, a, c)
			}
			b, _ := json.Marshal(got)
			if string(a) != string(b) {
				t.Errorf("%s: %s\nbecame %s", path, a, b)
			}
			return nil
		})
		if err != nil {
			t.Fatal(err)
		}
	}
	if read < 5 {
		t.Errorf("only %d jobs were read", read)
	}
	tricky := Spec{Name: "a", Title: "${x} %{y} \"q\" \\d\n", Rules: []Rule{{Follow: new(false), Allow: []string{`^/\d+$`}}}}
	if got, err := DecodeSpec("a", EncodeSpec(tricky)); err != nil || got.Title != tricky.Title || got.Rules[0].Allow[0] != tricky.Rules[0].Allow[0] || *got.Rules[0].Follow {
		t.Errorf("read back %+v, %v from\n%s", got, err, EncodeSpec(tricky))
	}
}
