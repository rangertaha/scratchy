package weburl

import "testing"

func TestPlatform(t *testing.T) {
	for host, want := range map[string]string{
		"one.blogspot.com": "blogspot.com", "www.a.co.uk": "a.co.uk", "a.co.uk": "a.co.uk", "news.a.com": "a.com",
		"x.github.io": "github.io", "127.0.0.1": "127.0.0.1", "localhost": "localhost",
	} {
		if got := Platform(host); got != want {
			t.Errorf("Platform(%q) = %q, want %q", host, got, want)
		}
	}
}
