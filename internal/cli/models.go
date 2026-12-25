package cli

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"maps"
	"slices"
	"text/tabwriter"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/model"
)

func models(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "models", Usage: "list the statistical models that decisions are made by, with their values",
		Action: func(ctx context.Context, c *cli.Command) error {
			l, err := client(c).Models(ctx)
			if err != nil {
				return err
			}
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			fmt.Fprintln(w, "MODEL\tREVISION\tVALUE")
			for _, m := range l {
				for _, k := range slices.Sorted(maps.Keys(m.Values)) {
					fmt.Fprintf(w, "%s\t%d\t%s = %v\n", m.Name, m.Revision, k, m.Values[k])
				}
			}
			return w.Flush()
		},
		Commands: []*cli.Command{
			{
				Name: "show", Usage: "print a model as JSON, to change and save it", ArgsUsage: "<model>",
				Action: func(ctx context.Context, c *cli.Command) error {
					m, err := client(c).Model(ctx, c.Args().First())
					if err != nil {
						return err
					}
					return printJSON(out, m)
				},
			},
			{
				Name: "save", Usage: "save the model in a file; its values hold for all jobs", ArgsUsage: "<model.json | ->",
				Action: func(ctx context.Context, c *cli.Command) error {
					file, src, err := read(c.Args().First())
					if err != nil {
						return err
					}
					var m model.Statistical
					if err := json.Unmarshal([]byte(src), &m); err != nil {
						return model.Invalid("%s: %v", file, err)
					}
					if m, err = client(c).SaveModel(ctx, m); err == nil {
						fmt.Fprintf(out, "%s is at revision %d\n", m.Name, m.Revision)
					}
					return err
				},
			},
			{
				Name: "reset", Usage: "go back to a model's built-in values", ArgsUsage: "<model>",
				Action: func(ctx context.Context, c *cli.Command) error {
					return client(c).ResetModel(ctx, c.Args().First())
				},
			},
		},
	}
}
