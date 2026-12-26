package cli

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"io"
	"net/url"
	"strconv"
	"strings"
	"text/tabwriter"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
)

func review(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "review", Usage: "list items to check, and correct the jobs that found them",
		Flags: []cli.Flag{
			&cli.StringFlag{Name: "job", Aliases: []string{"j"}, Usage: "only of this saved job"},
			&cli.StringFlag{Name: "domain", Aliases: []string{"d"}, Usage: "only from this site"},
			&cli.StringFlag{Name: "extractor", Aliases: []string{"e"}, Usage: "only of this extractor"},
			&cli.StringFlag{Name: "type", Aliases: []string{"t"}, Usage: "only items of this type, such as article"},
			&cli.BoolFlag{Name: "problems", Usage: "only those that lack something or have it wrong"},
			&cli.BoolFlag{Name: "odd", Usage: "those least like the rest of their site first"},
			&cli.Uint64Flag{Name: "before", Usage: "go on from this item"},
			&cli.IntFlag{Name: "limit", Aliases: []string{"n"}, Value: 20, Usage: "how many"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			l, err := client(c).ToReview(ctx, url.Values{
				"job": {c.String("job")}, "domain": {c.String("domain")}, "item": {c.String("extractor")}, "odd": {strconv.FormatBool(c.Bool("odd"))},
				"type": {c.String("type")}, "problems": {strconv.FormatBool(c.Bool("problems"))},
				"before": {strconv.FormatUint(c.Uint64("before"), 10)}, "limit": {strconv.Itoa(c.Int("limit"))},
			})
			if err != nil {
				return err
			}
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			for _, h := range l {
				fmt.Fprintf(w, "%d\t%s\t%s\t%s\t%s\t%s\n", h.Seq, h.JobName, cmp.Or(h.Type, h.Item), label(h.Data), h.URL, h.Problems)
			}
			return w.Flush()
		},
		Commands: []*cli.Command{
			{
				Name: "show", Usage: "show an item with the types of its props and what was corrected in its extractor, in JSON", ArgsUsage: "<item>",
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Args().Len() != 1 {
						return errors.New("give an item's number or id")
					}
					i, err := client(c).Item(ctx, c.Args().First())
					if err != nil {
						return err
					}
					return printJSON(out, i)
				},
			},
			{
				Name: "set", Usage: "give the right values of a page, as they stand on it, and the job is changed to find them", ArgsUsage: "<job> <url> <prop=value>...",
				Flags: []cli.Flag{&cli.StringFlag{Name: "extractor", Aliases: []string{"e"}, Usage: "which one, if the job has several"}},
				Action: func(ctx context.Context, c *cli.Command) error {
					return correct(ctx, out, client(c), c.String("extractor"), c.Args().Slice())
				},
			},
		},
	}
}

func correct(ctx context.Context, out io.Writer, api *apiclient.Client, extractor string, args []string) error {
	if len(args) < 3 {
		return errors.New("give a job, the URL of a page and prop=value")
	}
	in := model.Review{Job: args[0], URL: args[1], Item: extractor, Values: map[string]any{}}
	for _, a := range args[2:] {
		prop, text, ok := strings.Cut(a, "=")
		if !ok {
			return fmt.Errorf("%q is not prop=value", a)
		}
		in.Values[prop] = text
	}
	fixed, err := api.Review(ctx, in)
	if err != nil {
		return err
	}
	if len(fixed.Changes) == 0 {
		fmt.Fprintf(out, "%s finds these values already\n", fixed.Job)
	}
	for _, c := range fixed.Changes {
		fmt.Fprintf(out, "%s: %s\n", fixed.Job, c)
	}
	return nil
}

func itemTypes(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "types", Usage: "list the kinds of item, such as article, with how many there are",
		Flags: []cli.Flag{&cli.BoolFlag{Name: "json", Usage: "print their props too"}},
		Action: func(ctx context.Context, c *cli.Command) error {
			l, err := client(c).Types(ctx)
			if err != nil {
				return err
			}
			if c.Bool("json") {
				return printJSON(out, l)
			}
			w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
			fmt.Fprintln(w, "TYPE\tITEMS\tDESCRIPTION")
			for _, t := range l {
				fmt.Fprintf(w, "%s\t%d\t%s\n", t.Name, t.Items, t.Description)
			}
			return w.Flush()
		},
		Commands: []*cli.Command{
			{
				Name: "save", Usage: "add the types in a file, or change them", ArgsUsage: "<types.hcl | ->",
				Action: func(ctx context.Context, c *cli.Command) error {
					file, src, err := read(c.Args().First())
					if err != nil {
						return err
					}
					l, err := client(c).SaveTypes(ctx, file, src)
					if err == nil {
						fmt.Fprintf(out, "there are %d types\n", len(l))
					}
					return err
				},
			},
			{
				Name: "from", Usage: "make a type from one of a metadata standard, such as schema:Recipe", ArgsUsage: "<standard:type>",
				Flags: []cli.Flag{
					&cli.BoolFlag{Name: "all", Usage: "with every property it can have"},
					&cli.BoolFlag{Name: "save", Usage: "save it instead of printing it"},
				},
				Action: func(ctx context.Context, c *cli.Command) error {
					t, err := client(c).StandardType(ctx, c.Args().First(), c.Bool("all"))
					if err != nil {
						return err
					}
					if !c.Bool("save") {
						_, err = io.WriteString(out, t.Source)
						return err
					}
					if _, err := client(c).SaveTypes(ctx, "types.hcl", t.Source); err != nil {
						return err
					}
					fmt.Fprintf(out, "saved the type %s\n", t.ItemType.Name)
					return nil
				},
			},
			{
				Name: "schema", Usage: "print a type as a JSON Schema, to make a form of", ArgsUsage: "<type>",
				Action: func(ctx context.Context, c *cli.Command) error {
					s, err := client(c).Schema(ctx, c.Args().First())
					if err != nil {
						return err
					}
					return printJSON(out, s)
				},
			},
			{
				Name: "job", Usage: "write a job that looks for items of some types, to try and to change", ArgsUsage: "<type>...",
				Flags: []cli.Flag{
					&cli.StringSliceFlag{Name: "url", Usage: "where to start; may be given more than once", Required: true},
					&cli.StringFlag{Name: "name", Usage: "the job's name; without it, the site's"},
					&cli.BoolFlag{Name: "json", Usage: "write JSON instead of HCL"},
				},
				Action: func(ctx context.Context, c *cli.Command) error {
					d, err := client(c).Draft(ctx, c.String("name"), c.StringSlice("url"), c.Args().Slice())
					if err != nil {
						return err
					}
					if c.Bool("json") {
						return printJSON(out, d.Spec)
					}
					_, err = io.WriteString(out, d.Source)
					return err
				},
			},
			{
				Name: "delete", Usage: "remove a type; its items stay", ArgsUsage: "<type>",
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Args().Len() != 1 {
						return errors.New("give a type")
					}
					return client(c).DeleteType(ctx, c.Args().First())
				},
			},
		},
	}
}
