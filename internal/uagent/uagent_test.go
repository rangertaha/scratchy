package uagent

import (
	"testing"

	"golang.org/x/net/http/httpguts"
)

func TestLists(t *testing.T) {
	for name, l := range map[string][]string{"browsers": Browsers(), "mobile": Mobile(), "recent": Recent()} {
		if len(l) < 8 {
			t.Errorf("only %d %s", len(l), name)
		}
		seen := map[string]bool{}
		for _, s := range l {
			if s == "" || seen[s] || !httpguts.ValidHeaderFieldValue(s) {
				t.Errorf("%s: %q is empty, there twice or not a header", name, s)
			}
			seen[s] = true
		}
	}
}
