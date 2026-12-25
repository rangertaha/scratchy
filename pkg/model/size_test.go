package model

import "testing"

func TestParseSize(t *testing.T) {
	for text, want := range map[string]int64{"": 0, "0": 0, "1048576": 1 << 20, "500MB": 500_000_000, "1.5 GiB": 3 << 29, "2k": 2000, "7 b": 7, "1TB": 1e12} {
		if got, err := ParseSize(text); err != nil || got != want {
			t.Errorf("%q is %d, %v, not %d", text, got, err, want)
		}
	}
	for _, text := range []string{"MB", "-1", "5 apples", "5XB", "1e99", "1.2.3", "99999999TB"} {
		if got, err := ParseSize(text); err == nil {
			t.Errorf("%q is %d", text, got)
		}
	}
}
