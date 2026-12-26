package cli

import (
	"context"
	"fmt"
	"io"
	"text/tabwriter"
	"time"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/model"
)

func siteMetrics(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "metrics", Usage: "show how sites are doing: traffic, speed, errors and items in their latest run", ArgsUsage: "[site]",
		Flags: []cli.Flag{
			&cli.StringFlag{Name: "sort", Value: "fetches", Usage: "fetches, bytes, items, errors, throttled or slow"},
			&cli.IntFlag{Name: "limit", Aliases: []string{"n"}, Value: 20, Usage: "how many sites"},
			&cli.BoolFlag{Name: "json", Usage: "print all the numbers"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			var l []model.SiteMetrics
			var err error
			if name := c.Args().First(); name != "" {
				var s model.Site
				if s, err = client(c).Site(ctx, name); err == nil && s.Metrics != nil {
					l = append(l, *s.Metrics)
				}
			} else {
				l, err = client(c).SiteMetrics(ctx, c.String("sort"), c.Int("limit"))
			}
			if err != nil {
				return err
			}
			if c.Bool("json") {
				return printJSON(out, l)
			}
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			fmt.Fprintln(w, "SITE\tAT\tPAGES\tCACHED\tMB\tAVG MS\tMAX MS\tERRORS\tTHROTTLED\tFAILED\tITEMS\tREJECTED")
			for _, m := range l {
				fmt.Fprintf(w, "%s\t%s\t%d\t%d\t%.1f\t%.0f\t%d\t%.1f%%\t%d\t%d\t%d\t%d\n", m.Site, m.At.Local().Format(time.DateTime), m.Fetches, m.CacheHits, float64(m.Bytes)/1e6, m.AvgMillis, m.MaxMillis, 100*m.ErrorRate, m.Throttled, m.Failed, m.Items, m.Rejected)
			}
			return w.Flush()
		},
	}
}
