package client

import (
	"bufio"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"

	"github.com/rangertaha/scratchy/internal/model"
)

// Stream says which items to follow.
type Stream struct {
	Jobs, Types []string
	// After is the seq to start after; empty means only items stored from now
	// on. It moves along, so that the same Stream can go on where it stopped.
	After string
	// Stop ends the stream when there are no more items.
	Stop bool
}

type lost struct{ error }

func (l lost) Unwrap() error { return l.error }

// Lost reports whether a stream ended because the server could not be reached
// or went away.
func Lost(err error) bool { return errors.As(err, new(lost)) }

// Stream calls fn with each item as it is stored.
func (c *Client) Stream(ctx context.Context, s *Stream, fn func(model.FeedItem) error) error {
	q := url.Values{"job": s.Jobs, "type": s.Types}
	if s.After != "" {
		q.Set("after", s.After)
	}
	if s.Stop {
		q.Set("follow", "false")
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, c.base+"/v1/items/stream?"+q.Encode(), nil)
	if err != nil {
		return err
	}
	if c.token != "" {
		req.Header.Set("Authorization", "Bearer "+c.token)
	}
	// It lasts as long as the caller wants.
	resp, err := (&http.Client{Transport: c.http.Transport}).Do(req)
	if err != nil {
		return lost{fmt.Errorf("is the scratchy server running? %w", err)}
	}
	defer func() { _ = resp.Body.Close() }()
	if resp.StatusCode != http.StatusOK {
		e := &model.Error{}
		if json.NewDecoder(resp.Body).Decode(e) != nil || e.Message == "" {
			return fmt.Errorf("the server answered %s", resp.Status)
		}
		if e.Kind == model.KindUnavailable {
			return lost{e}
		}
		return e
	}
	in := bufio.NewReader(resp.Body)
	for {
		line, err := in.ReadBytes('\n')
		if err != nil {
			if s.Stop && len(line) == 0 && errors.Is(err, io.EOF) {
				return nil
			}
			return lost{errors.New("the server ended the stream")}
		}
		if len(line) == 1 {
			continue
		}
		var i model.FeedItem
		if err := json.Unmarshal(line, &i); err != nil {
			return err
		}
		if err := fn(i); err != nil {
			return err
		}
		if n, _ := strconv.ParseUint(s.After, 10, 64); i.Seq > n || s.After == "" {
			s.After = strconv.FormatUint(i.Seq, 10)
		}
	}
}
