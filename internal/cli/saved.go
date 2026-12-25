package cli

import (
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/url"
	"os"
	"path/filepath"
	"strconv"
	"sync"
	"text/tabwriter"
	"time"

	"github.com/urfave/cli/v3"

	apiclient "github.com/rangertaha/scratchy/services/api/client"
)

func named(fn func(context.Context, *apiclient.Client, string) error) cli.ActionFunc {
	return func(ctx context.Context, c *cli.Command) error {
		if c.Args().Len() == 0 {
			return errors.New("give the name of a saved job")
		}
		for _, name := range c.Args().Slice() {
			if err := fn(ctx, client(c), name); err != nil {
				return err
			}
		}
		return nil
	}
}

func saved(out, errOut io.Writer) *cli.Command {
	enable := func(on bool) cli.ActionFunc {
		return named(func(ctx context.Context, c *apiclient.Client, name string) error {
			_, err := c.Enable(ctx, name, on)
			return err
		})
	}
	return &cli.Command{
		Name: "saved", Usage: "keep jobs in the database, to run by name or on their schedule",
		Commands: []*cli.Command{
			{
				Name: "import", Usage: "save job files without running them", ArgsUsage: "<file or directory>...",
				Action: func(ctx context.Context, c *cli.Command) error {
					return importJobs(ctx, client(c), c.Args().Slice(), out, errOut)
				},
			},
			{
				Name: "list", Usage: "list saved jobs by name",
				Flags: []cli.Flag{
					&cli.StringFlag{Name: "search", Aliases: []string{"q"}, Usage: "text in the name, title or domains"},
					&cli.StringFlag{Name: "country", Usage: "two-letter country code"},
					&cli.StringFlag{Name: "topic"},
					&cli.StringFlag{Name: "status", Usage: "idle, queued or running"},
					&cli.BoolFlag{Name: "enabled", Usage: "only enabled jobs, or with --enabled=false only disabled ones"},
					&cli.StringFlag{Name: "after", Usage: "start after this name"},
					&cli.IntFlag{Name: "limit", Value: 50},
				},
				Action: func(ctx context.Context, c *cli.Command) error {
					q := url.Values{
						"q": {c.String("search")}, "country": {c.String("country")}, "topic": {c.String("topic")}, "status": {c.String("status")},
						"after": {c.String("after")}, "limit": {strconv.Itoa(c.Int("limit"))},
					}
					if c.IsSet("enabled") {
						q.Set("enabled", strconv.FormatBool(c.Bool("enabled")))
					}
					jobs, err := client(c).SavedJobs(ctx, q)
					if err != nil {
						return err
					}
					w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
					fmt.Fprintln(w, "NAME\tCOUNTRY\tENABLED\tSTATUS\tOK\tFAILED\tNEXT\tTITLE")
					for _, j := range jobs {
						next := "-"
						if j.Next != nil && j.Enabled {
							next = j.Next.Local().Format(time.DateTime)
						}
						fmt.Fprintf(w, "%s\t%s\t%t\t%s\t%d\t%d\t%s\t%s\n", j.Name, j.Country, j.Enabled, j.Status, j.RunsOK, j.RunsBad, next, j.Title)
					}
					return w.Flush()
				},
			},
			{
				Name: "show", Usage: "show a saved job as JSON", ArgsUsage: "<name>",
				Action: named(func(ctx context.Context, c *apiclient.Client, name string) error {
					j, err := c.SavedJob(ctx, name)
					if err != nil {
						return err
					}
					return printJSON(out, j)
				}),
			},
			{
				Name: "run", Usage: "run a saved job now", ArgsUsage: "<name>...",
				Action: named(func(ctx context.Context, c *apiclient.Client, name string) error {
					j, err := c.Run(ctx, name)
					if err == nil {
						fmt.Fprintln(out, j.ID)
					}
					return err
				}),
			},
			{Name: "enable", Usage: "let a job run", ArgsUsage: "<name>...", Action: enable(true)},
			{Name: "disable", Usage: "keep a job from running, by hand or on its schedule", ArgsUsage: "<name>...", Action: enable(false)},
			{
				Name: "delete", Usage: "forget a saved job; its past runs stay", ArgsUsage: "<name>...",
				Action: named(func(ctx context.Context, c *apiclient.Client, name string) error { return c.DeleteSaved(ctx, name) }),
			},
		},
	}
}

// importJobs saves every job file under the paths, several at once.
func importJobs(ctx context.Context, c *apiclient.Client, paths []string, out, errOut io.Writer) error {
	if len(paths) == 0 {
		return errors.New("give job files or directories of them")
	}
	var files []string
	for _, p := range paths {
		err := filepath.WalkDir(p, func(f string, d fs.DirEntry, err error) error {
			if err == nil && !d.IsDir() && (f == p || filepath.Ext(f) == ".hcl") {
				files = append(files, f)
			}
			return err
		})
		if err != nil {
			return err
		}
	}
	work := make(chan []apiclient.File)
	var wg sync.WaitGroup
	var mu sync.Mutex
	var failed error
	ok, bad := 0, 0
	refuse := func(name, why string) { // mu is held
		if bad++; bad <= 20 {
			fmt.Fprintf(errOut, "%s: %s\n", name, why)
		}
	}
	for range 4 {
		wg.Go(func() {
			for batch := range work {
				res, err := c.SaveMany(ctx, batch)
				mu.Lock()
				if err != nil {
					failed = err
				} else {
					ok += res.Saved
				}
				for name, why := range res.Errors {
					refuse(name, why)
				}
				mu.Unlock()
			}
		})
	}
	var batch []apiclient.File
	size := 0
	for _, f := range files {
		src, err := os.ReadFile(f)
		if err != nil {
			mu.Lock()
			refuse(f, err.Error())
			mu.Unlock()
			continue
		}
		if len(batch) == 200 || (len(batch) > 0 && size+len(src) > apiclient.MaxBatch) {
			work <- batch
			batch, size = nil, 0
		}
		batch, size = append(batch, apiclient.File{Name: f, Source: string(src)}), size+len(src)
		if ctx.Err() != nil {
			break
		}
	}
	if len(batch) > 0 {
		work <- batch
	}
	close(work)
	wg.Wait()
	fmt.Fprintf(out, "%d saved\n", ok)
	switch {
	case failed != nil:
		return failed
	case bad > 0:
		return fmt.Errorf("%d files were not saved", bad)
	}
	return ctx.Err()
}
