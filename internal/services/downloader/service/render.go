package service

import (
	"bytes"
	"context"
	"errors"
	"net/http"
	"net/url"
	"strings"
	"time"

	"golang.org/x/net/html"
	"golang.org/x/net/html/atom"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	webdriverclient "github.com/rangertaha/scratchy/internal/services/webdriver/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// noBrowserFor is how long pages are not sent to a browser after there was none.
const noBrowserFor = time.Minute

// little is the text, in bytes, below which a page with scripts counts as empty.
const little = 250

// page gets a page, by way of a browser if the job's render setting has it so.
// It is asked for over HTTP first: that tells its status, type and where it leads,
// and most pages need no more.
func (s *downloader) page(ctx context.Context, r *Request) (Response, error) {
	settings := r.Job.Spec.Settings
	_, raw := Raw(ctx)
	// What a middleware logs in to is not opened in a browser, which would have to
	// send the password to every host that the page loads from.
	secret := r.Header.Get("Authorization") != "" || r.Header.Get("Cookie") != ""
	if settings.Render == model.RenderNever || raw || secret {
		return s.plain(ctx, r)
	}
	f, ttl, key := r.fetch, settings.CacheTime(), ""
	if f.Job != "" && ttl > 0 {
		key = weburl.Fingerprint("rendered\n" + r.key())
		if res, ok, err := s.cached(ctx, r, key, ttl); ok || err != nil {
			return res, err
		}
	}
	res, err := s.plain(ctx, r)
	if err != nil || res.Status/100 != 2 || extract.Readable(res.ContentType) != "html" {
		return res, err
	}
	auto := settings.Render == model.RenderAuto
	if auto && !needsBrowser(res.Body) {
		return res, nil
	}
	if err := s.over(ctx, r); err != nil {
		return res, err
	}
	out, body, err := s.render(ctx, r)
	if err != nil {
		if ctx.Err() != nil || errors.As(err, new(later)) || errors.As(err, new(ownError)) {
			return res, err
		}
		why := model.AsError(err)
		none := why.Kind == model.KindUnavailable
		// Rather the page as it was sent than none.
		if auto && (none || f.Job == "" || f.Attempt >= *settings.Retries) {
			s.rendered.WithLabelValues("kept").Inc()
			return res, nil
		}
		s.rendered.WithLabelValues("failed").Inc()
		err = errors.New("browser: " + why.Message)
		if why.Kind == model.KindInvalid {
			err = permanent{err}
		}
		return res, err
	}
	s.rendered.WithLabelValues("rendered").Inc()
	if r.Job.ID != "" && settings.Bytes() > 0 {
		if err := s.spend(ctx, r.Job.ID, out.Bytes); err != nil {
			return res, ownError{err}
		}
	}
	if f.Job != "" {
		e := analyzerclient.Event{Kind: analyzerclient.Rendered, Host: weburl.Host(r.URL), Bytes: int(out.Bytes), Millis: out.Millis}
		if err := s.events.Record(ctx, f.Job, f.ID(), e); err != nil {
			return res, ownError{err}
		}
	}
	res.Cached, res.fetched = false, time.Now().UTC()
	if to, away := elsewhere(r, out.URL); away {
		// A script led to another site. The scheduler decides if the job goes there.
		res.Status, res.Location, res.Body, res.packed, res.same = http.StatusFound, to, nil, nil, nil
		return res, nil
	}
	res.ContentType = "text/html; charset=utf-8"
	res.Body, res.same, res.packed = body, body, out.HTML
	if key != "" {
		p := downloaderclient.Cached{URL: r.URL, ContentType: res.ContentType, FetchedAt: res.fetched, Size: len(body), Body: out.HTML}
		if err := s.cache.put(ctx, key, p, ttl); err != nil {
			s.Log.Warn("cache a page", "url", r.URL, "error", err)
		}
	}
	return res, nil
}

func (s *downloader) render(ctx context.Context, r *Request) (out webdriverclient.Rendered, body []byte, err error) {
	if time.Now().UnixNano() < s.noBrowser.Load() {
		return out, nil, model.Errorf(model.KindUnavailable, "there is none")
	}
	for _, fn := range r.before { // the site is asked once more
		if err := fn(ctx); err != nil {
			return out, nil, err
		}
	}
	agent := r.Header.Get("User-Agent")
	if agent == "" {
		agent = s.Config.Downloader.UserAgent
	}
	out, err = s.browsers.Render(ctx, webdriverclient.Page{URL: r.URL, Agent: agent, Language: r.Header.Get("Accept-Language")})
	if err != nil {
		if model.AsError(err).Kind == model.KindUnavailable && ctx.Err() == nil {
			s.noBrowser.Store(time.Now().Add(noBrowserFor).UnixNano())
			s.Log.Warn("pages are not rendered for now", "error", err)
		}
		return out, nil, err
	}
	if out.Status >= 400 {
		return out, nil, model.Errorf(model.KindInternal, "http %d", out.Status)
	}
	if body, err = unpack(out.HTML); err != nil {
		return out, nil, err
	}
	return out, body, nil
}

// elsewhere reports whether the browser ended up outside the job's domains.
func elsewhere(r *Request, at string) (string, bool) {
	base, err := url.Parse(r.URL)
	if err != nil {
		return "", false
	}
	to, ok := weburl.Resolve(base, at)
	return to, ok && weburl.Host(to) != weburl.Host(r.URL) && !weburl.NewDomains(r.Job.Spec.Domains).HasURL(to)
}

// needsBrowser reports whether a page has scripts and next to no text, or says
// that it needs JavaScript.
func needsBrowser(page []byte) bool {
	z := html.NewTokenizer(bytes.NewReader(page))
	scripts, text, without := 0, 0, false
	var in atom.Atom // an element whose text is not the page's
	for {
		switch z.Next() {
		case html.ErrorToken:
			return scripts > 0 && (text < little || (without && text < 4*little))
		case html.StartTagToken:
			name, more := z.TagName()
			a := atom.Lookup(name)
			switch a {
			case atom.Script:
				data := false
				for more {
					var k, v []byte
					k, v, more = z.TagAttr()
					data = data || (string(k) == "type" && strings.Contains(string(v), "json"))
				}
				if !data {
					scripts++
				}
				in = a
			case atom.Style, atom.Noscript, atom.Title, atom.Template:
				in = a
			}
		case html.EndTagToken:
			if name, _ := z.TagName(); atom.Lookup(name) == in {
				in = 0
			}
		case html.TextToken:
			switch t := bytes.TrimSpace(z.Text()); in {
			case 0:
				text += len(t)
			case atom.Noscript:
				without = without || bytes.Contains(bytes.ToLower(t), []byte("javascript"))
			}
		}
	}
}
