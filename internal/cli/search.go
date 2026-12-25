package cli

import (
	"context"
	"errors"
	"fmt"
	"io"
	"net/url"
	"strconv"
	"strings"
	"text/tabwriter"

	"github.com/urfave/cli/v3"
)

func search(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "search", Usage: "find items by what they say", ArgsUsage: "<text>",
		Flags: []cli.Flag{
			&cli.StringFlag{Name: "extractor", Aliases: []string{"e"}, Usage: "only items of this extractor"},
			&cli.StringFlag{Name: "domain", Aliases: []string{"d"}, Usage: "only from this site"},
			&cli.IntFlag{Name: "limit", Aliases: []string{"n"}, Value: 10, Usage: "how many"},
			&cli.BoolFlag{Name: "json", Usage: "print the whole items"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			if c.Args().Len() == 0 {
				return errors.New("give a text to look for")
			}
			l, err := client(c).Search(ctx, strings.Join(c.Args().Slice(), " "), url.Values{
				"item": {c.String("extractor")}, "domain": {c.String("domain")}, "limit": {strconv.Itoa(c.Int("limit"))},
			})
			if err != nil {
				return err
			}
			if c.Bool("json") {
				return printJSON(out, l)
			}
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			for _, h := range l {
				fmt.Fprintf(w, "%.2f\t%s\t%s\t%s\n", h.Score, h.Item, label(h.Data), h.URL)
			}
			return w.Flush()
		},
	}
}

func label(data map[string]any) string {
	for _, k := range []string{"title", "headline", "name", "symbol", "description"} {
		if v, _ := data[k].(string); v != "" {
			if r := []rune(v); len(r) > 70 {
				v = string(r[:70]) + "…"
			}
			return strings.Join(strings.Fields(v), " ")
		}
	}
	return "-"
}

func sites(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "sites", Usage: "list the sites there are, or show one: its jobs, its kinds of URL and the sites like it", ArgsUsage: "[site]",
		Commands: []*cli.Command{siteMetrics(out)},
		Flags: []cli.Flag{
			&cli.StringFlag{Name: "search", Aliases: []string{"q"}, Usage: "only names with this in them"},
			&cli.StringFlag{Name: "topic", Usage: "only sites about this topic or one below it"},
			&cli.StringFlag{Name: "after", Usage: "go on after this one"},
			&cli.IntFlag{Name: "limit", Aliases: []string{"n"}, Value: 100, Usage: "how many"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			if name := c.Args().First(); name != "" {
				s, err := client(c).Site(ctx, name)
				if err != nil {
					return err
				}
				fmt.Fprintf(w, "%s: %d items; jobs: %s\n", s.Name, s.Items, strings.Join(s.Jobs, ", "))
				if len(s.Topics) > 0 {
					fmt.Fprintln(w, "\nTOPIC\tBY")
				}
				for _, t := range s.Topics {
					fmt.Fprintf(w, "%s\t%s\n", levels(t), strings.Join(t.By, ", "))
				}
				if len(s.Patterns) > 0 {
					fmt.Fprintln(w, "\nPAGES\tITEMS\tURL")
				}
				for _, p := range s.Patterns {
					fmt.Fprintf(w, "%d\t%d\t%s\n", p.Pages, p.Items, p.Pattern)
				}
				if len(s.Similar) > 0 {
					fmt.Fprintln(w, "\nLIKE IT\tSITE")
				}
				for _, n := range s.Similar {
					fmt.Fprintf(w, "%.2f\t%s\n", n.Score, n.Name)
				}
				return w.Flush()
			}
			l, err := client(c).Sites(ctx, url.Values{"q": {c.String("search")}, "after": {c.String("after")}, "topic": {c.String("topic")}, "limit": {strconv.Itoa(c.Int("limit"))}})
			if err != nil {
				return err
			}
			for _, s := range l {
				var about []string
				for _, t := range s.Topics {
					about = append(about, t.Name)
				}
				fmt.Fprintf(w, "%s\t%d items\t%s\n", s.Name, s.Items, strings.Join(about, "; "))
			}
			return w.Flush()
		},
	}
}
