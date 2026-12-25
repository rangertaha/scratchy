package service

import (
	"bytes"
	"compress/gzip"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"testing"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/guard"
)

func TestPublic(t *testing.T) {
	for a, want := range map[string]bool{
		"8.8.8.8": true, "2606:4700::1111": true, "127.0.0.1": false, "10.1.2.3": false, "169.254.169.254": false, "100.64.0.1": false,
		"0.0.0.0": false, "::1": false, "::ffff:127.0.0.1": false, "fd00::1": false, "fe80::1": false, "64:ff9b::7f00:1": false, "224.0.0.1": false,
	} {
		if got := guard.Public(netip.MustParseAddr(a)); got != want {
			t.Errorf("public(%s) = %v", a, got)
		}
	}
}

func TestDownload(t *testing.T) {
	s := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		switch r.URL.Path {
		case "/big":
			_, _ = w.Write(make([]byte, 2000))
		case "/map.xml.gz":
			w.Header().Set("Content-Type", "application/gzip")
			z := gzip.NewWriter(w)
			_, _ = z.Write([]byte(`<?xml version="1.0"?><urlset/>`))
			_ = z.Close()
		case "/bomb.gz":
			w.Header().Set("Content-Type", "application/gzip")
			z := gzip.NewWriter(w)
			_, _ = z.Write(bytes.Repeat([]byte{'a'}, 100000))
			_ = z.Close()
		case "/moved":
			http.Redirect(w, r, "/big", http.StatusFound)
		}
	}))
	defer s.Close()
	cfg := &config.Downloader{Type: "http", UserAgent: "t/1", Timeout: "5s", MaxBody: 1000}
	if _, err := NewHTTP(cfg).Download(t.Context(), s.URL, nil); !errors.Is(err, guard.ErrPrivate) || !errors.As(err, new(permanent)) {
		t.Errorf("a private address: %v", err)
	}
	cfg.AllowPrivate = true
	d := NewHTTP(cfg)
	for _, p := range []string{"/big", "/bomb.gz"} {
		if _, err := d.Download(t.Context(), s.URL+p, nil); !errors.As(err, new(permanent)) {
			t.Errorf("%s: %v, want it refused for good", p, err)
		}
	}
	r, err := d.Download(t.Context(), s.URL+"/map.xml.gz", nil)
	if err != nil || r.ContentType != "text/xml; charset=utf-8" || !bytes.Contains(r.Body, []byte("urlset")) {
		t.Errorf("gzip sitemap: %s %q %v", r.ContentType, r.Body, err)
	}
	if r, err = d.Download(t.Context(), s.URL+"/moved", nil); err != nil || r.Status != 302 || r.Location != "/big" {
		t.Errorf("redirect: %+v %v", r, err)
	}
}
