package topics

import (
	"strings"
	"testing"
)

func TestText(t *testing.T) {
	l := IPTC()
	tennis, _ := l.Find("tennis")
	if s := l.Text(tennis); !strings.HasPrefix(s, "sport, ") || !strings.Contains(s, "tennis. ") {
		t.Errorf("text %q", s)
	}
}
