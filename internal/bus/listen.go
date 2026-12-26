package bus

import (
	"errors"
	"net"
	"syscall"
	"time"
)

// handover is how long a process that is stopping may still hold its ports.
const handover = 15 * time.Second

// Listen is net.Listen, but waits for an address that the process before this
// one still uses.
func Listen(address string) (net.Listener, error) { return listen(address, handover) }

func listen(address string, patience time.Duration) (net.Listener, error) {
	for end := time.Now().Add(patience); ; time.Sleep(100 * time.Millisecond) {
		l, err := net.Listen("tcp", address)
		if !errors.Is(err, syscall.EADDRINUSE) || time.Now().After(end) {
			return l, err
		}
	}
}
