package standards

import "testing"

func TestFind(t *testing.T) {
	s := All()
	l := s.List()
	if len(l) != 9 || l[0].Name > l[1].Name {
		t.Errorf("%d standards: %+v", len(l), l)
	}
	for _, x := range l {
		if x.Types == 0 || x.Props == 0 {
			t.Errorf("%s is empty: %+v", x.Name, x)
		}
	}
	types := s.Find("schema", "cookTime", 10)
	if len(types) != 1 || types[0].Name != "Recipe" || len(types[0].Parents) != 1 || types[0].Parents[0] != "HowTo" || types[0].Props != nil {
		t.Errorf("with a cooking time: %+v", types)
	}
	if r, err := s.Type("schema:Recipe"); err != nil || len(r.Props) == 0 {
		t.Errorf("a search took the props of the type: %+v, %v", r, err)
	}
	if l := s.Find("", "", 5); len(l) != 5 {
		t.Errorf("%d types with a limit of 5", len(l))
	}
	if l := s.Find("nothing", "", 5); l == nil || len(l) != 0 {
		t.Errorf("types of no standard: %+v", l)
	}
}
