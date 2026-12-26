package cli

import (
	"context"
	"fmt"
	"io"
	"strings"
	"text/tabwriter"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/model"
)

// levels writes a topic with those above it.
func levels(t model.SiteTopic) string {
	names := make([]string, len(t.Levels))
	for i, l := range t.Levels {
		names[i] = l.Name
	}
	return strings.Join(names, " > ")
}

func topics(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "topics", Usage: "list the IPTC topics at the top, or those under one", ArgsUsage: "[code]",
		Flags: []cli.Flag{
			&cli.StringFlag{Name: "search", Aliases: []string{"q"}, Usage: "topics anywhere with this in their name"},
			&cli.IntFlag{Name: "limit", Aliases: []string{"n"}, Value: 100, Usage: "how many"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			l, err := client(c).Topics(ctx, c.Args().First(), c.String("search"), c.Int("limit"))
			if err != nil {
				return err
			}
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			fmt.Fprintln(w, "CODE\tLEVEL\tBELOW\tSITES\tTOPIC")
			for _, t := range l {
				fmt.Fprintf(w, "%s\t%d\t%d\t%d\t%s\n", t.Code, t.Level, t.Below, t.Sites, t.Name)
			}
			return w.Flush()
		},
	}
}
