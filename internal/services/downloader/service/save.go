package service

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"hash/maphash"
	"net/http"
	"net/url"
	"slices"

	"github.com/rangertaha/scratchy/internal/middleware"
	"github.com/rangertaha/scratchy/internal/model"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// maxRedirects is how many a file may take. Those of a page go through the
// scheduler.
const maxRedirects = 5

type rawKey struct{}

// Raw returns how much of a response may be read when it is for a file, which is
// kept as it comes, even if it is compressed.
func Raw(ctx context.Context) (most int64, ok bool) {
	most, ok = ctx.Value(rawKey{}).(int64)
	return most, ok
}

// save downloads a file into the file store. An error of kind invalid or not
// found means that trying again will not help.
func (s *downloader) save(ctx context.Context, q downloaderclient.Save) (f model.File, err error) {
	job, ok, err := s.jobs.Get(ctx, q.Job)
	if err != nil {
		return f, err
	}
	if !ok {
		return f, model.Errorf(model.KindNotFound, "no job %q", q.Job)
	}
	ctx = context.WithValue(ctx, rawKey{}, q.Most)
	at := q.URL
	var res Response
	for hop := 0; ; hop++ {
		res, err = s.next(ctx, s.paced(&Request{Job: job, URL: at, Header: http.Header{"Accept": {"*/*"}}, svc: s}))
		if err != nil {
			if why, ok := middleware.Reason(err); ok {
				switch why {
				case robotsTxt:
					why = "robots.txt forbids it"
				case byteLimit:
					why = "the job has reached its byte_limit"
				}
				return f, model.Invalid("%s", why)
			}
			if errors.As(err, new(permanent)) {
				return f, model.Invalid("%s", reason(err))
			}
			if errors.As(err, new(later)) {
				return f, model.Errorf(model.KindUnavailable, "%s", err)
			}
			return f, errors.New(reason(err))
		}
		if res.Status/100 != 3 || res.Location == "" {
			break
		}
		base, err := url.Parse(at)
		if err != nil {
			return f, model.Invalid("%v", err)
		}
		to, ok := weburl.Resolve(base, res.Location)
		if !ok || hop == maxRedirects {
			return f, model.Invalid("too many redirects, or one that leads nowhere")
		}
		at = to
	}
	switch {
	case res.Status/100 == 2:
	case res.Status == http.StatusRequestTimeout || res.Status == http.StatusTooManyRequests || res.Status >= 500:
		return f, model.Errorf(model.KindInternal, "http %d", res.Status)
	default:
		return f, model.Errorf(model.KindNotFound, "http %d", res.Status)
	}
	sum := sha256.Sum256(res.Body)
	f = model.File{ID: hex.EncodeToString(sum[:]), ContentType: res.ContentType, Size: int64(len(res.Body))}
	if err := s.events.Record(ctx, q.Job, "file."+weburl.Fingerprint(q.URL), analyzerclient.Event{Kind: analyzerclient.File, Host: weburl.Host(at), Status: res.Status, Bytes: len(res.Body)}); err != nil {
		return f, err
	}
	return f, s.Files.Write(ctx, model.FileName(f.ID), f.ContentType, bytes.NewReader(res.Body))
}

// paced keeps the job's delay between the files of a host, unless the throttle
// does so for all requests. Pages have the scheduler for that.
func (s *downloader) paced(r *Request) *Request {
	delay := r.Job.Spec.Settings.DelayTime()
	for _, m := range s.Config.Middleware {
		if m.Stage == "downloader" && m.Name == "throttle" {
			return r
		}
	}
	r.Before(func(ctx context.Context) error {
		d := max(delay, r.crawlDelay)
		if d == 0 {
			return nil
		}
		t := &throttle{least: d, most: d, start: d, randomize: true, seed: seed}
		return t.wait(ctx, r, weburl.Host(r.URL))
	})
	return r
}

var seed = maphash.MakeSeed()

// types that a file may have been sent as when nobody said what it is.
var vague = []string{"", "application/octet-stream", "binary/octet-stream"}

func sniff(ct string, body []byte) string {
	if slices.Contains(vague, ct) {
		return http.DetectContentType(body)
	}
	return ct
}
