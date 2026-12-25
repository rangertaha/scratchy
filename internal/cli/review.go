package cli

import (
	"cmp"
	"context"
	"encoding/json"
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
	say := func(status string) cli.ActionFunc {
		return func(ctx context.Context, c *cli.Command) error {
			if c.Args().Len() == 0 {
				return errors.New("give the numbers of items")
			}
			for _, a := range c.Args().Slice() {
				n, err := strconv.ParseUint(a, 10, 64)
				if err != nil {
					return fmt.Errorf("%q is not an item's number", a)
				}
				if _, err := client(c).Review(ctx, n, model.Review{Status: status}); err != nil {
					return err
				}
				fmt.Fprintf(out, "%d is %s\n", n, status)
			}
			return nil
		}
	}
	return &cli.Command{
		Name: "review", Usage: "list items to check, say which are right and correct the others",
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
				fmt.Fprintf(w, "%d\t%s\t%s\t%s\t%s\n", h.Seq, cmp.Or(h.Type, h.Item), label(h.Data), h.URL, h.Problems)
			}
			return w.Flush()
		},
		Commands: []*cli.Command{
			{
				Name: "show", Usage: "show an item with the types of its props and its corrections, in JSON", ArgsUsage: "<item>",
				Action: func(ctx context.Context, c *cli.Command) error {
					n, err := strconv.ParseUint(c.Args().First(), 10, 64)
					if err != nil {
						return errors.New("give an item's number")
					}
					i, err := client(c).Item(ctx, n)
					if err != nil {
						return err
					}
					return printJSON(out, i)
				},
			},
			{Name: "ok", Usage: "say that items are right", ArgsUsage: "<item>...", Action: say(model.Valid)},
			{Name: "bad", Usage: "say that items are wrong as a whole", ArgsUsage: "<item>...", Action: say(model.Bad)},
			{
				Name: "set", Usage: "correct props of an item; lists are JSON, and nothing after = takes a prop away", ArgsUsage: "<item> <prop=value>...",
				Action: func(ctx context.Context, c *cli.Command) error {
					return correct(ctx, out, client(c), c.Args().Slice())
				},
			},
		},
	}
}

func correct(ctx context.Context, out io.Writer, api *apiclient.Client, args []string) error {
	if len(args) < 2 {
		return errors.New("give an item's number and prop=value")
	}
	n, err := strconv.ParseUint(args[0], 10, 64)
	if err != nil {
		return fmt.Errorf("%q is not an item's number", args[0])
	}
	values := map[string]any{}
	for _, a := range args[1:] {
		prop, text, ok := strings.Cut(a, "=")
		if !ok {
			return fmt.Errorf("%q is not prop=value", a)
		}
		values[prop] = text
		if text == "" {
			values[prop] = nil
		} else if text[0] == '[' || text[0] == '{' {
			var v any
			if json.Unmarshal([]byte(text), &v) == nil {
				values[prop] = v
			}
		}
	}
	i, err := api.Review(ctx, n, model.Review{Values: values})
	if err != nil {
		return err
	}
	for _, c := range i.Corrections {
		was, _ := json.Marshal(c.Was)
		now, _ := json.Marshal(c.Now)
		fmt.Fprintf(out, "%s: %s, was %s\n", c.Prop, now, was)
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
			fmt.Fprintln(w, "TYPE\tITEMS\tPROBLEMS\tDESCRIPTION")
			for _, t := range l {
				fmt.Fprintf(w, "%s\t%d\t%d\t%s\n", t.Name, t.Items, t.Problems, t.Description)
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
