package bus

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"github.com/nats-io/nats.go"

	"github.com/rangertaha/scratchy/internal/model"
)

const (
	callTimeout = 10 * time.Second
	// slowTimeout is for methods that wait for a web site.
	slowTimeout = 50 * time.Second
	// startTime is how long to wait for a service that is starting.
	startTime = 3 * time.Second
)

type reply struct {
	Error *model.Error    `json:"error,omitempty"`
	Data  json.RawMessage `json:"data,omitempty"`
}

// Serve answers requests to a service's method until ctx ends. Instances
// share a queue group, so each request goes to one of them.
func Serve[Req, Resp any](ctx context.Context, b *Bus, m *Meter, service, method string, fn func(context.Context, Req) (Resp, error)) error {
	return serve(ctx, b, m, service, method, callTimeout, fn)
}

// ServeSlow is Serve for a method that takes long. Ask it with CallSlow.
func ServeSlow[Req, Resp any](ctx context.Context, b *Bus, m *Meter, service, method string, fn func(context.Context, Req) (Resp, error)) error {
	return serve(ctx, b, m, service, method, slowTimeout, fn)
}

func serve[Req, Resp any](ctx context.Context, b *Bus, m *Meter, service, method string, timeout time.Duration, fn func(context.Context, Req) (Resp, error)) error {
	return b.subscribe(ctx, rpcPrefix+service+"."+method, service, func(msg *nats.Msg) {
		m.Busy.Add(1)
		defer m.Busy.Add(-1)
		var out reply
		var req Req
		err := json.Unmarshal(msg.Data, &req)
		if err != nil {
			err = model.Invalid("bad request: %s", err)
		} else {
			hctx, cancel := context.WithTimeout(ctx, timeout)
			defer cancel()
			err = safely(func() error {
				resp, err := fn(hctx, req)
				if err != nil {
					return err
				}
				out.Data, err = json.Marshal(resp)
				return err
			})
		}
		if err != nil {
			out = reply{Error: model.AsError(err)}
			if out.Error.Kind == model.KindInternal {
				m.Errors.Add(1)
				b.Log.Warn("request failed", "service", service, "method", method, "error", err)
			}
		}
		m.Handled.Add(1)
		data, _ := json.Marshal(out)
		if int64(len(data))+1024 > b.nc.MaxPayload() {
			data, _ = json.Marshal(reply{Error: model.AsError(model.Invalid("the answer is too large to send: %d bytes", len(data)))})
		}
		if err := msg.Respond(data); err != nil {
			b.Log.Warn("respond", "service", service, "method", method, "error", err)
		}
	})
}

// Call asks one instance of a service. It waits a little for a service that
// is starting.
func Call[Req, Resp any](ctx context.Context, b *Bus, service, method string, req Req) (Resp, error) {
	return call[Req, Resp](ctx, b, service, method, callTimeout, startTime, req)
}

// CallSlow is Call for a method served with ServeSlow.
func CallSlow[Req, Resp any](ctx context.Context, b *Bus, service, method string, req Req) (Resp, error) {
	return call[Req, Resp](ctx, b, service, method, slowTimeout, startTime, req)
}

// CallPatiently is Call for work that can wait while no instance is there, as
// during a restart.
func CallPatiently[Req, Resp any](ctx context.Context, b *Bus, service, method string, req Req) (Resp, error) {
	return call[Req, Resp](ctx, b, service, method, slowTimeout, slowTimeout, req)
}

func call[Req, Resp any](ctx context.Context, b *Bus, service, method string, timeout, patience time.Duration, req Req) (Resp, error) {
	var resp Resp
	data, err := json.Marshal(req)
	if err != nil {
		return resp, err
	}
	ctx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	for start := time.Now(); ; {
		msg, err := b.nc.RequestWithContext(ctx, rpcPrefix+service+"."+method, data)
		if errors.Is(err, nats.ErrNoResponders) && time.Since(start) < patience {
			sleep(ctx, 100*time.Millisecond)
			continue
		}
		if err != nil {
			return resp, model.Errorf(model.KindUnavailable, "the %s service did not answer: %s", service, err)
		}
		var r reply
		if err := json.Unmarshal(msg.Data, &r); err != nil {
			return resp, err
		}
		if r.Error != nil {
			return resp, r.Error
		}
		return resp, json.Unmarshal(r.Data, &resp)
	}
}

// Signal sends a message that may be lost, to one instance of a service.
func (b *Bus) Signal(service, name string, v any) error {
	data, err := json.Marshal(v)
	if err != nil {
		return err
	}
	return b.nc.Publish(signalPrefix+service+"."+name, data)
}

// OnSignal handles a service's signals until ctx ends.
func OnSignal[T any](ctx context.Context, b *Bus, m *Meter, service, name string, fn func(context.Context, T) error) error {
	return b.subscribe(ctx, signalPrefix+service+"."+name, service, func(msg *nats.Msg) {
		var v T
		if json.Unmarshal(msg.Data, &v) != nil {
			return
		}
		hctx, cancel := context.WithTimeout(ctx, callTimeout)
		defer cancel()
		if err := safely(func() error { return fn(hctx, v) }); err != nil && ctx.Err() == nil {
			m.Errors.Add(1)
			b.Log.Warn("signal failed", "service", service, "signal", name, "error", err)
			return
		}
		m.Handled.Add(1)
	})
}

func (b *Bus) subscribe(ctx context.Context, subject, queue string, fn func(*nats.Msg)) error {
	sub, err := b.nc.QueueSubscribe(subject, queue, func(m *nats.Msg) { go fn(m) })
	if err != nil {
		return err
	}
	context.AfterFunc(ctx, func() { _ = sub.Unsubscribe() })
	return b.nc.FlushTimeout(5 * time.Second)
}
