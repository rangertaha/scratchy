package app

import (
	"bytes"
	"fmt"
	"image"
	"image/png"
	"net/http"
	"net/http/httptest"
	"strings"
	"sync"
	"testing"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
)

// TestFiles downloads the images and files that items point to.
func TestFiles(t *testing.T) {
	t.Parallel()
	var pic bytes.Buffer
	if err := png.Encode(&pic, image.NewGray(image.Rect(0, 0, 800, 400))); err != nil {
		t.Fatal(err)
	}
	gz := []byte{0x1f, 0x8b, 1, 2, 3} // kept as it comes
	var mu sync.Mutex
	asked := map[string]int{}
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		mu.Lock()
		asked[r.URL.Path]++
		mu.Unlock()
		switch r.URL.Path {
		case "/robots.txt":
			fmt.Fprint(w, "User-agent: *\nDisallow: /secret/\n")
		case "/", "/two":
			w.Header().Set("Content-Type", "text/html")
			fmt.Fprint(w, `<h1>x</h1><a href="/two">2</a><img src="/moved.png"><i data-f="/a.gz"></i><i data-f="/gone.pdf"></i><i data-f="/secret/b.pdf"></i><i data-f="/big"></i>`)
		case "/moved.png":
			http.Redirect(w, r, "/pic.png", http.StatusFound)
		case "/pic.png":
			w.Header().Set("Content-Type", "image/png")
			_, _ = w.Write(pic.Bytes())
		case "/a.gz":
			w.Header().Set("Content-Type", "application/gzip")
			_, _ = w.Write(gz)
		case "/big":
			_, _ = w.Write(make([]byte, 200_000))
		default:
			http.NotFound(w, r)
		}
	}))
	t.Cleanup(site.Close)
	cfg := settings(t)
	cfg.Files = &config.Files{MaxSize: 100_000}
	d := start(t, cfg)
	d.healthy(t)
	ctx := t.Context()
	src := fmt.Sprintf(`job "media" {
  start_urls = [%q]
  rule {
    id        = "all"
    allow     = ["^/"]
    extractor = "page"
  }
  extractor "page" {
    prop "title" {
      selector {
        kind  = "css"
        value = "h1"
      }
    }
    prop "picture" {
      selector {
        kind  = "attr"
        value = "img@src"
      }
    }
    prop "docs" {
      type = "list(string)"
      selector {
        kind  = "attr"
        value = "i@data-f"
      }
    }
  }
  settings {
    delay  = "0s"
    images = ["picture"]
    files  = ["docs"]
  }
}`, site.URL+"/")
	if _, err := d.Submit(ctx, "bad.hcl", strings.Replace(src, `["docs"]`, `["attachments"]`, 1)); err == nil || !strings.Contains(err.Error(), "attachments") {
		t.Errorf("files of a prop that is not there: %v", err)
	}
	v := d.until(t, d.submit(t, src), model.Completed)
	items, err := d.Items(ctx, v.ID, "page", 0, 10)
	if err != nil || len(items) != 2 {
		t.Fatalf("%+v, %v", items, err)
	}
	var picture *model.File
	for _, i := range items {
		got := map[string]model.Attached{}
		for _, f := range i.Files {
			got[strings.TrimPrefix(f.URL, site.URL)] = f
		}
		p := got["/moved.png"].File
		if p == nil || p.Width != 800 || p.Height != 400 || !p.Thumbnail || p.ContentType != "image/png" {
			t.Fatalf("picture %+v of %+v", p, i.Files)
		}
		if picture != nil && picture.ID != p.ID {
			t.Errorf("the same picture is kept twice")
		}
		picture = p
		if f := got["/a.gz"].File; f == nil || f.Size != int64(len(gz)) {
			t.Errorf("archive %+v", got["/a.gz"])
		}
		for path, why := range map[string]string{"/gone.pdf": "404", "/secret/b.pdf": "robots.txt", "/big": "larger than"} {
			if f := got[path]; f.File != nil || !strings.Contains(f.Error, why) {
				t.Errorf("%s: %+v, want an error with %q", path, f, why)
			}
		}
	}
	mu.Lock()
	if asked["/secret/b.pdf"] != 0 {
		t.Error("robots.txt was not obeyed for a file")
	}
	mu.Unlock()
	f, err := d.File(ctx, picture.ID)
	if err != nil || len(f.Items) != 2 {
		t.Errorf("file %+v, %v", f, err)
	}
	var whole, small bytes.Buffer
	if err := d.Content(ctx, picture.ID, false, &whole); err != nil || !bytes.Equal(whole.Bytes(), pic.Bytes()) {
		t.Errorf("%d bytes, %v", whole.Len(), err)
	}
	if err := d.Content(ctx, picture.ID, true, &small); err != nil {
		t.Fatal(err)
	}
	if c, kind, err := image.DecodeConfig(&small); err != nil || kind != "jpeg" || c.Width != 320 || c.Height != 160 {
		t.Errorf("thumbnail %s %+v, %v", kind, c, err)
	}
	for _, id := range []string{"..%2f..%2fetc%2fpasswd", strings.Repeat("0", 64)} {
		if err := d.Content(ctx, id, false, &small); model.AsError(err).Kind != model.KindNotFound {
			t.Errorf("file %q gave %v", id, err)
		}
	}
}
