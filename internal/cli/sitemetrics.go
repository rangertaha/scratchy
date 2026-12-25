package cli

import (
	"context"
	"fmt"
	"io"
	"text/tabwriter"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/model"
)

func siteMetrics(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "metrics", Usage: "show how sites are doing: traffic, speed, errors and items; for one site by day", ArgsUsage: "[site]",
		Flags: []cli.Flag{
			&cli.IntFlag{Name: "days", Value: 7, Usage: "how many days back, today included"},
			&cli.StringFlag{Name: "sort", Value: "fetches", Usage: "fetches, bytes, items, errors, throttled or slow"},
			&cli.IntFlag{Name: "limit", Aliases: []string{"n"}, Value: 20, Usage: "how many sites"},
			&cli.BoolFlag{Name: "json", Usage: "print all the numbers"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			var l []model.SiteMetrics
			var err error
			head, name := "SITE", c.Args().First()
			if name != "" {
				head = "DAY"
				l, err = client(c).SiteDays(ctx, name, c.Int("days"))
			} else {
				l, err = client(c).SiteTotals(ctx, c.Int("days"), c.String("sort"), c.Int("limit"))
			}
			if err != nil {
				return err
			}
			if c.Bool("json") {
				return printJSON(out, l)
			}
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			fmt.Fprintln(w, head+"\tPAGES\tCACHED\tMB\tAVG MS\tMAX MS\tERRORS\tTHROTTLED\tFAILED\tFILES\tITEMS\tREJECTED")
			for _, m := range l {
				first := m.Site
				if name != "" {
					first = m.Day
				}
				fmt.Fprintf(w, "%s\t%d\t%d\t%.1f\t%.0f\t%d\t%.1f%%\t%d\t%d\t%d\t%d\t%d\n", first, m.Fetches, m.CacheHits, float64(m.Bytes)/1e6, m.AvgMillis, m.MaxMillis, 100*m.ErrorRate, m.Throttled, m.Failed, m.Files, m.Items, m.Rejected)
			}
			return w.Flush()
		},
	}
}
