// Package service is the XML spider: it finds the links and items in
// feeds, sitemaps and other XML.
package service

import (
	"context"

	"github.com/rangertaha/scratchy/pkg/extract"
	"github.com/rangertaha/scratchy/pkg/micro"
	"github.com/rangertaha/scratchy/pkg/spider"
	"github.com/rangertaha/scratchy/services/xmlspider/client"
)

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	return spider.Run(ctx, env, ready, client.Kind, (*extract.Rules).XML)
}
