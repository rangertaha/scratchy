package cli

import (
	"cmp"
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"text/tabwriter"
	"time"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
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
				Name: "show", Usage: "show a saved job and its latest runs as JSON, or with --hcl its file", ArgsUsage: "<name>",
				Flags: []cli.Flag{&cli.BoolFlag{Name: "hcl", Usage: "only the job file"}},
				Action: func(ctx context.Context, c *cli.Command) error {
					return named(func(ctx context.Context, api *apiclient.Client, name string) error {
						j, err := api.SavedJob(ctx, name)
						if err != nil {
							return err
						}
						if c.Bool("hcl") {
							_, err = io.WriteString(out, j.Source)
							return err
						}
						j.Source = ""
						return printJSON(out, j)
					})(ctx, c)
				},
			},
			{
				Name: "edit", Usage: "change a saved job in $EDITOR", ArgsUsage: "<name>",
				Action: named(func(ctx context.Context, c *apiclient.Client, name string) error { return edit(ctx, c, name, out) }),
			},
			{
				Name: "check", Usage: "say what is wrong with a job and how to fix it; the exit code is 1 when it does not work", ArgsUsage: "<name>",
				Flags: []cli.Flag{
					&cli.BoolFlag{Name: "run", Usage: "run the job first"},
					&cli.DurationFlag{Name: "wait", Value: 10 * time.Minute, Usage: "how long to wait for a run to end"},
					&cli.BoolFlag{Name: "json", Usage: "print JSON"},
				},
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Args().Len() != 1 {
						return errors.New("give a job's name")
					}
					name, api := c.Args().First(), client(c)
					var k model.Check
					var err error
					if c.Bool("run") {
						k, err = api.RunAndCheck(ctx, name, c.Duration("wait"))
					} else {
						k, err = api.Check(ctx, name)
					}
					if err != nil {
						return err
					}
					if c.Bool("json") {
						err = printJSON(out, k)
					} else {
						printCheck(out, k)
					}
					if err == nil && !k.OK {
						err = fmt.Errorf("job %q does not work yet", name)
					}
					return err
				},
			},
			{
				Name: "run", Usage: "run saved jobs now, or with --all queue every enabled one", ArgsUsage: "<name>...",
				Flags: []cli.Flag{
					&cli.BoolFlag{Name: "all", Usage: "queue all enabled jobs; a few run at once"},
					&cli.StringFlag{Name: "search", Aliases: []string{"q"}, Usage: "with --all, only jobs with this in the name, title or domains"},
					&cli.StringFlag{Name: "country", Usage: "with --all, only this country's"},
					&cli.StringFlag{Name: "topic", Usage: "with --all, only this topic's"},
				},
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Bool("all") {
						if c.Args().Len() > 0 {
							return errors.New("give names or --all, not both")
						}
						n, err := client(c).RunMany(ctx, url.Values{"q": {c.String("search")}, "country": {c.String("country")}, "topic": {c.String("topic")}})
						if err == nil {
							fmt.Fprintln(out, n, "queued")
						}
						return err
					}
					if c.IsSet("search") || c.IsSet("country") || c.IsSet("topic") {
						return errors.New("search, country and topic need --all")
					}
					return named(func(ctx context.Context, c *apiclient.Client, name string) error {
						j, err := c.Run(ctx, name)
						if err == nil {
							fmt.Fprintln(out, j.ID)
						}
						return err
					})(ctx, c)
				},
			},
			{
				Name: "evidence", Usage: "show what there is to improve a job by, in JSON", ArgsUsage: "<name>",
				Action: named(func(ctx context.Context, api *apiclient.Client, name string) error {
					e, err := api.Evidence(ctx, name)
					if err != nil {
						return err
					}
					return printJSON(out, e)
				}),
			},
			{
				Name: "compare", Usage: "show what a changed spec does with a job's cached pages, in JSON", ArgsUsage: "<name> <job.hcl | ->",
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Args().Len() != 2 {
						return errors.New("give a job and a file")
					}
					file, src, err := read(c.Args().Get(1))
					if err != nil {
						return err
					}
					d, err := client(c).Compare(ctx, c.Args().First(), file, src)
					if err != nil {
						return err
					}
					return printJSON(out, d)
				},
			},
			{
				Name: "revert", Usage: "go back to an earlier revision, as from what the analyzer changed", ArgsUsage: "<name>",
				Flags: []cli.Flag{&cli.Int64Flag{Name: "revision", Usage: "the revision; the last but one by default"}},
				Action: func(ctx context.Context, c *cli.Command) error {
					return named(func(ctx context.Context, api *apiclient.Client, name string) error {
						j, err := api.Revert(ctx, name, c.Int64("revision"))
						if err == nil {
							fmt.Fprintf(out, "%s is at revision %d\n", name, j.Revision)
						}
						return err
					})(ctx, c)
				},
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

// edit opens a job's file in an editor and saves what comes back. The file is
// kept when that fails, so that no work is lost.
func edit(ctx context.Context, c *apiclient.Client, name string, out io.Writer) error {
	j, err := c.SavedJob(ctx, name)
	if err != nil {
		return err
	}
	f, err := os.CreateTemp("", "scratchy-*.hcl")
	if err != nil {
		return err
	}
	_, err = f.WriteString(j.Source)
	if err := errors.Join(err, f.Close()); err != nil {
		return err
	}
	editor := cmp.Or(os.Getenv("VISUAL"), os.Getenv("EDITOR"), "vi")
	// Through the shell, as an editor may be set with options.
	cmd := exec.CommandContext(ctx, "sh", "-c", editor+` "$1"`, "sh", f.Name())
	cmd.Stdin, cmd.Stdout, cmd.Stderr = os.Stdin, os.Stdout, os.Stderr
	if err := cmd.Run(); err != nil {
		return fmt.Errorf("%s: %w; the file is %s", editor, err, f.Name())
	}
	b, err := os.ReadFile(f.Name())
	if err != nil {
		return err
	}
	if string(b) == j.Source {
		fmt.Fprintln(out, name, "is unchanged")
		return os.Remove(f.Name())
	}
	kept := func(err error) error { return fmt.Errorf("%w; your changes are in %s", err, f.Name()) }
	spec, err := model.DecodeSpec(name, b)
	if err != nil {
		return kept(err)
	}
	if spec.Name != name {
		return kept(fmt.Errorf("the job is called %q now: a job cannot be renamed", spec.Name))
	}
	saved, err := c.Change(ctx, name, string(b), j.Revision)
	if err != nil {
		return kept(err)
	}
	fmt.Fprintf(out, "%s saved as revision %d\n", name, saved.Revision)
	return os.Remove(f.Name())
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

func shared(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "shared", Usage: "manage the patterns, selectors and extractors that jobs share",
		Commands: []*cli.Command{
			{
				Name: "import", Usage: "save the patterns, selectors and extractor blocks of files", ArgsUsage: "<file | ->...",
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Args().Len() == 0 {
						return errors.New("give a file")
					}
					for _, f := range c.Args().Slice() {
						name, src, err := read(f)
						if err != nil {
							return err
						}
						n, err := client(c).Share(ctx, name, src)
						if err != nil {
							return err
						}
						fmt.Fprintf(out, "%s: %d saved\n", name, n)
					}
					return nil
				},
			},
			{
				Name: "list", Usage: "list them, with how many saved jobs use each",
				Action: func(ctx context.Context, c *cli.Command) error {
					all, err := client(c).Shared(ctx)
					if err != nil {
						return err
					}
					w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
					fmt.Fprintln(w, "KIND\tNAME\tREVISION\tJOBS")
					for _, s := range all {
						fmt.Fprintf(w, "%s\t%s\t%d\t%d\n", s.Kind, s.Name, s.Revision, s.Jobs)
					}
					return w.Flush()
				},
			},
			{
				Name: "show", Usage: "print all of them, or those named, as a file", ArgsUsage: "[name]...",
				Action: func(ctx context.Context, c *cli.Command) error {
					all, err := client(c).Shared(ctx)
					for _, s := range all {
						if n := c.Args().Slice(); len(n) == 0 || slices.Contains(n, s.Name) {
							fmt.Fprint(out, s.Source)
						}
					}
					return err
				},
			},
			{
				Name: "delete", Usage: "remove one that no job uses", ArgsUsage: "<patterns | selectors | extractor> <name>",
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Args().Len() != 2 {
						return errors.New("give patterns, selectors or extractor, and a name")
					}
					return client(c).DeleteShared(ctx, c.Args().Get(0), c.Args().Get(1))
				},
			},
		},
	}
}

func printCheck(out io.Writer, k model.Check) {
	fmt.Fprintf(out, "%s revision %d, run %s %s: %d pages, %d items\n", k.Job, k.Revision, k.Run, k.State, k.Pages, k.Items)
	for _, f := range k.Findings {
		where := strings.Trim(f.Extractor+"."+f.Prop, ".")
		if where != "" {
			where += ": "
		}
		fmt.Fprintf(out, "\n%s: %s%s\n  fix: %s\n", f.Severity, where, f.Problem, f.Fix)
		for _, u := range f.Examples {
			fmt.Fprintf(out, "  see: %s\n", u)
		}
	}
}
