package topics

import "testing"

func TestIPTC(t *testing.T) {
	l := IPTC()
	if len(l.Topics) < 1300 || len(l.children[""]) != 17 {
		t.Fatalf("%d topics, %d at the top", len(l.Topics), len(l.children[""]))
	}
	seen := map[string]int{"": 0}
	for _, x := range l.Topics {
		above, ok := seen[x.Parent]
		if !ok || x.Level != above+1 || x.Name == "" {
			t.Errorf("%+v is at level %d under one at %d (%v)", x, x.Level, above, ok)
		}
		seen[x.Code] = x.Level
	}
	for text, want := range map[string]string{
		"sport": "sport", "Sports": "sport", "Politics": "politics and government", "business": "economy, business and finance",
		"science-and-technology": "science and technology", "Politik": "politics and government",
		"medtop:15000000": "sport", "latest": "", "": "",
	} {
		if x, _ := l.Find(text); x.Name != want {
			t.Errorf("%q is %q, want %q", text, x.Name, want)
		}
	}
	x, ok := l.Find("tennis")
	p := l.Path(x.Code)
	if !ok || len(p) != x.Level || p[0].Name != "sport" || p[len(p)-1].Code != x.Code {
		t.Errorf("the path of tennis is %+v", p)
	}
	found := false
	for _, c := range l.Under(p[0].Code) {
		found = found || c == x.Code
	}
	if !found {
		t.Error("tennis is not under sport")
	}
}
