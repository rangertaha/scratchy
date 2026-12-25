package weburl

import (
	"net/url"
	"testing"
)

func TestResolve(t *testing.T) {
	base, _ := url.Parse("https://A.test/dir/page?x=1")
	for in, want := range map[string]string{
		"../b/./c/":            "https://a.test/b/c/",
		"HTTP://A.TEST:80":     "http://a.test/",
		"https://a.test:8443/": "https://a.test:8443/",
		"?b=2&a=1#f":           "https://a.test/dir/page?a=1&b=2",
		"https://u:p@a.test/x": "https://a.test/x",
		"http://[::1]:80/":     "http://[::1]/",
		"/a%2Fb":               "https://a.test/a%2Fb",
		"javascript:alert(1)":  "",
		"mailto:x@a.test":      "",
		"http://":              "",
	} {
		got, _ := Resolve(base, in)
		if got != want {
			t.Errorf("Resolve(%q) = %q, want %q", in, got, want)
		}
	}
}

func TestParseDomain(t *testing.T) {
	for in, want := range map[string]string{
		" Example.COM ": "example.com", "https://www.a.test:81/x?y": "www.a.test", "*.a.test": "a.test", "bücher.example.": "xn--bcher-kva.example",
		"domain": "", "a b.test": "", "": "", "a..test": "", "a_b.test": "",
	} {
		if got, ok := ParseDomain(in); got != want || ok != (want != "") {
			t.Errorf("ParseDomain(%q) = %q, %v; want %q", in, got, ok, want)
		}
	}
}

func TestInDomains(t *testing.T) {
	d := NewDomains([]string{"a.test"})
	for u, want := range map[string]bool{"http://a.test/": true, "http://www.a.test:81/": true, "http://nota.test/": false, "http://a.test.evil/": false} {
		if d.HasURL(u) != want {
			t.Errorf("InDomains(%q) != %v", u, want)
		}
	}
}

func TestResolveKeepsMeaning(t *testing.T) {
	base, _ := url.Parse("https://münchen.example/a/")
	for ref, want := range map[string]string{
		"/t?123": "/t?123", "/t?b=1&a": "/t?a&b=1", "/t?a=": "/t?a=", "/t?b=2&b=1&a=x y": "/t?a=x+y&b=2&b=1", "/t?x=1;y=2": "/t?x=1;y=2",
		"/t?a=%zz&A": "/t?a=%zz&A", "/lo\nng": "/long", "https://MÜNCHEN.example/x": "/x",
	} {
		if got, ok := Resolve(base, ref); !ok || got != "https://xn--mnchen-3ya.example"+want {
			t.Errorf("%q: %q %v", ref, got, ok)
		}
	}
}
