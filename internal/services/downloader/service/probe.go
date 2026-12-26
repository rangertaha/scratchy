package service

import (
	"context"
	"net/http"
	"net/url"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// hops is how many redirects a probe follows.
const hops = 5

func (s *downloader) probe(ctx context.Context, p downloaderclient.Probe) (downloaderclient.Probed, error) {
	return probe(ctx, s, s.next, p)
}

// Probe looks at the start of a page without a server. It does not read
// robots.txt.
func Probe(ctx context.Context, cfg *config.Config, p downloaderclient.Probe) (downloaderclient.Probed, error) {
	d, err := Open(cfg.Downloader)
	if err != nil {
		return downloaderclient.Probed{}, err
	}
	next, err := Middleware.Wrap(cfg.Middleware, func(ctx context.Context, r *Request) (Response, error) { return r.ask(ctx, d) })
	if err != nil {
		return downloaderclient.Probed{}, err
	}
	return probe(ctx, nil, next, p)
}

func probe(ctx context.Context, s *downloader, next Handler, p downloaderclient.Probe) (downloaderclient.Probed, error) {
	out := downloaderclient.Probed{URL: p.URL}
	u, err := url.Parse(p.URL)
	if err != nil || u.Host == "" || u.Scheme != "http" && u.Scheme != "https" {
		return out, model.Invalid("%q is not the URL of a web page", p.URL)
	}
	if p.Bytes < 0 {
		return out, model.Invalid("bytes must not be negative")
	}
	if p.Bytes == 0 {
		p.Bytes = downloaderclient.ProbeBytes
	}
	spec := model.Spec{Name: "probe", Domains: []string{u.Hostname()}, StartURLs: []string{p.URL}, Settings: &model.Settings{Render: model.RenderNever}}
	if err := spec.Normalize(); err != nil {
		return out, err
	}
	at := u.String()
	for range hops {
		res, err := next(ctx, &Request{Job: model.Job{Spec: spec}, URL: at, Header: http.Header{}, svc: s, probe: p.Bytes})
		if why, ok := middleware.Reason(err); ok {
			if why == robotsTxt {
				why = "robots.txt forbids " + at
			}
			return out, model.Errorf(model.KindConflict, "%s", why)
		}
		if err != nil {
			return out, model.Errorf(model.KindUnavailable, "fetch %s: %s", at, reason(err))
		}
		if at != p.URL {
			out.Final = at
		}
		out.Status, out.ContentType, out.Millis = res.Status, res.ContentType, res.Took.Milliseconds()
		out.Size, out.Read, out.Cut = res.Size, len(res.Body), res.Cut
		base, err := url.Parse(at)
		if err != nil {
			return out, err
		}
		to, ok := weburl.Resolve(base, res.Location)
		if res.Status/100 != 3 || res.Location == "" || !ok {
			out.Head = extract.ReadHead(at, res.ContentType, res.Body)
			return out, nil
		}
		at = to
	}
	return out, model.Errorf(model.KindConflict, "%s leads from one address to the next", p.URL)
}
