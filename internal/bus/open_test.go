package bus

import (
	"context"
	"log/slog"
	"net"
	"testing"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
)

func TestOpenWaits(t *testing.T) {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	addr := l.Addr().String()
	_ = l.Close()
	quiet := slog.New(slog.DiscardHandler)
	early := make(chan error, 1)
	go func() {
		b, err := Open(t.Context(), &config.NATS{URL: "nats://" + addr, Token: "k", Replicas: 1}, t.TempDir(), quiet)
		if err == nil {
			b.Close()
		}
		early <- err
	}()
	time.Sleep(500 * time.Millisecond)
	s, err := Open(t.Context(), &config.NATS{Listen: addr, Token: "k", Replicas: 1}, t.TempDir(), quiet)
	if err != nil {
		t.Fatal(err)
	}
	defer s.Close()
	if err := <-early; err != nil {
		t.Errorf("a process that started before the server: %v", err)
	}
	began := time.Now()
	if _, err := Open(t.Context(), &config.NATS{URL: "nats://" + addr, Token: "wrong", Replicas: 1}, t.TempDir(), quiet); err == nil || time.Since(began) > 5*time.Second {
		t.Errorf("a wrong token: %v after %s", err, time.Since(began))
	}
	ctx, cancel := context.WithTimeout(t.Context(), time.Second)
	defer cancel()
	if _, err := Open(ctx, &config.NATS{URL: "nats://127.0.0.1:1", Replicas: 1}, t.TempDir(), quiet); err == nil {
		t.Error("connected to nothing")
	}
}
