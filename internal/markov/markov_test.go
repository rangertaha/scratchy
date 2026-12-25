package markov

import "testing"

func TestSee(t *testing.T) {
	c := Chain{Keep: 0.99, Return: 0.02, Good: 0.95, Luck: 0.1}
	b := Unknown
	for range 50 {
		b = c.See(b, true)
	}
	if b < 0.99 {
		t.Errorf("after 50 good signs %.3f", b)
	}
	if one := c.See(b, false); one < 0.8 {
		t.Errorf("one bad sign takes it to %.3f", one)
	}
	// However long it held, a few in a row show that it changed.
	for range 4 {
		b = c.See(b, false)
	}
	if b > 0.1 {
		t.Errorf("after four bad signs %.3f", b)
	}
	for range 3 {
		b = c.See(b, true)
	}
	if b < 0.8 {
		t.Errorf("after it came back %.3f", b)
	}
}
