package service

import (
	"context"
	"math/rand/v2"
	"strconv"
	"time"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/middleware"
)

// byteLimit is why a page or file was skipped once a run had downloaded as much
// as its byte_limit allows.
const byteLimit = "byte limit"

// ask gets a response from the site, unless the run has spent its byte_limit.
// All downloaders count together. What is on its way when the limit is reached
// still arrives.
func (s *downloader) ask(ctx context.Context, r *Request) (Response, error) {
	if err := s.over(ctx, r); err != nil {
		return Response{}, err
	}
	res, err := r.ask(ctx, s.d)
	if err != nil || r.Job.Spec.Settings.Bytes() == 0 || r.Job.ID == "" {
		return res, err
	}
	if err := s.spend(ctx, r.Job.ID, int64(len(res.Body))); err != nil {
		return res, ownError{err}
	}
	return res, nil
}

// over is an error once the run has spent its byte_limit.
func (s *downloader) over(ctx context.Context, r *Request) error {
	limit := r.Job.Spec.Settings.Bytes()
	if limit == 0 || r.Job.ID == "" {
		return nil
	}
	spent, _, err := s.spent(ctx, r.Job.ID)
	if err != nil {
		return ownError{err}
	}
	if spent >= limit {
		return middleware.Ignore(byteLimit)
	}
	return nil
}

func (s *downloader) spent(ctx context.Context, run string) (n int64, revision uint64, err error) {
	e, err := s.Bus.KV(bus.SpentBucket).Get(ctx, run)
	if bus.NotFound(err) {
		return 0, 0, nil
	}
	if err != nil {
		return 0, 0, err
	}
	n, err = strconv.ParseInt(string(e.Value()), 10, 64)
	return n, e.Revision(), err
}

func (s *downloader) spend(ctx context.Context, run string, n int64) error {
	kv := s.Bus.KV(bus.SpentBucket)
	for n > 0 {
		had, revision, err := s.spent(ctx, run)
		if err != nil {
			return err
		}
		now := strconv.AppendInt(nil, had+n, 10)
		if revision == 0 {
			_, err = kv.Create(ctx, run, now)
		} else {
			_, err = kv.Update(ctx, run, now, revision)
		}
		if !bus.Conflict(err) {
			return err
		}
		select { // another download was first
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(rand.N(10 * time.Millisecond)):
		}
	}
	return nil
}
