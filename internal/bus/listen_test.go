package bus

import (
	"testing"
	"time"
)

func TestListen(t *testing.T) {
	old, err := listen("127.0.0.1:0", 0)
	if err != nil {
		t.Fatal(err)
	}
	address := old.Addr().String()
	if l, err := listen(address, 150*time.Millisecond); err == nil {
		_ = l.Close()
		t.Fatal("two listen on one address")
	}
	time.AfterFunc(200*time.Millisecond, func() { _ = old.Close() })
	l, err := listen(address, 10*time.Second)
	if err != nil {
		t.Fatalf("after the other is gone: %v", err)
	}
	_ = l.Close()
}
