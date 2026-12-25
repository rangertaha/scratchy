// Package service is the XML spider: it finds the links and items in
// feeds, sitemaps and other XML.
package service

import (
	"context"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/services/xmlspider/client"
	"github.com/rangertaha/scratchy/internal/spider"
)

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	return spider.Run(ctx, env, ready, client.Kind, (*extract.Rules).XML)
}
