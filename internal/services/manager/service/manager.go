// Package service is the manager service: it knows which instances of which
// services are alive.
package service

import (
	"context"
	"encoding/json"
	"errors"
	"slices"
	"strings"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/micro"
	managerclient "github.com/rangertaha/scratchy/internal/services/manager/client"
	webdriverclient "github.com/rangertaha/scratchy/internal/services/webdriver/client"
)

// Run runs the service. The registry is a bucket whose entries expire, so any
// instance can answer and one that dies drops out by itself.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	kv := env.Bus.KV(bus.RegistryBucket)
	beats := env.Metrics.Counter("heartbeats_total", "Heartbeats received.", "from")
	err := errors.Join(
		bus.OnSignal(ctx, env.Bus, env.Meter, managerclient.Service, managerclient.SignalHeartbeat, func(ctx context.Context, i managerclient.Instance) error {
			beats.WithLabelValues(i.Service).Inc()
			key := i.Service + "." + i.Instance
			if i.Leaving {
				return kv.Delete(ctx, key)
			}
			return env.Bus.PutJSON(ctx, bus.RegistryBucket, key, i)
		}),
		bus.Serve(ctx, env.Bus, env.Meter, managerclient.Service, managerclient.MethodServices, func(ctx context.Context, _ struct{}) (managerclient.Overview, error) {
			var o managerclient.Overview
			live := map[string]bool{}
			err := env.Bus.Each(ctx, bus.RegistryBucket, func(data []byte) {
				var i managerclient.Instance
				if json.Unmarshal(data, &i) == nil {
					o.Instances = append(o.Instances, i)
					live[i.Service] = true
				}
			})
			slices.SortFunc(o.Instances, func(a, b managerclient.Instance) int {
				return strings.Compare(a.Service+a.Instance, b.Service+b.Instance)
			})
			for _, s := range config.Services {
				// A crawl does without a browser.
				if s != webdriverclient.Service && !live[s] {
					o.Missing = append(o.Missing, s)
				}
			}
			return o, err
		}),
	)
	if err != nil {
		return err
	}
	ready()
	<-ctx.Done()
	return nil
}
