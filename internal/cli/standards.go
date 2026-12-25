package cli

import (
	"context"
	"fmt"
	"io"
	"strings"
	"text/tabwriter"

	"github.com/urfave/cli/v3"
)

func metadata(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "standards", Usage: "list the metadata standards, the types of one, or a type such as schema:Recipe", ArgsUsage: "[standard | standard:type]",
		Flags: []cli.Flag{
			&cli.StringFlag{Name: "search", Aliases: []string{"q"}, Usage: "types with this in their name or in that of a property"},
			&cli.IntFlag{Name: "limit", Aliases: []string{"n"}, Value: 100, Usage: "how many"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			name, search := c.Args().First(), c.String("search")
			switch {
			case strings.Contains(name, ":"):
				t, err := client(c).StandardType(ctx, name, false)
				if err != nil {
					return err
				}
				fmt.Fprintf(out, "%s: %s\n\n", name, t.Description)
				fmt.Fprintln(w, "PROPERTY\tVALUE\tFROM\tDESCRIPTION")
				for _, p := range t.Props {
					fmt.Fprintf(w, "%s\t%s\t%s\t%s\n", p.Name, strings.Join(p.Values, " or "), p.From, p.Description)
				}
			case name != "" || search != "":
				l, err := client(c).StandardTypes(ctx, name, search, c.Int("limit"))
				if err != nil {
					return err
				}
				for _, t := range l {
					fmt.Fprintf(w, "%s:%s\t%s\n", t.Standard, t.Name, t.Description)
				}
			default:
				l, err := client(c).Standards(ctx)
				if err != nil {
					return err
				}
				fmt.Fprintln(w, "STANDARD\tTYPES\tPROPERTIES\tTITLE\tURL")
				for _, s := range l {
					fmt.Fprintf(w, "%s\t%d\t%d\t%s\t%s\n", s.Name, s.Types, s.Props, s.Title, s.URL)
				}
			}
			return w.Flush()
		},
	}
}
