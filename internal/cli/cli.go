// Package cli is the scratchy command line.
package cli

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"maps"
	"os"
	"os/signal"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"syscall"
	"text/tabwriter"
	"time"

	"github.com/modelcontextprotocol/go-sdk/mcp"
	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/app"
	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/mcpserver"
	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/natsctl"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	downloader "github.com/rangertaha/scratchy/internal/services/downloader/service"
	"github.com/rangertaha/scratchy/internal/standards"
	"github.com/rangertaha/scratchy/internal/version"
)

func userAgent() string {
	return "scratchy/" + strings.TrimPrefix(version.Version, "v") + " (+https://github.com/rangertaha/scratchy)"
}

func client(c *cli.Command) *apiclient.Client {
	return apiclient.New(c.String("server"), c.String("token"))
}

// Execute runs the command line and returns the exit code.
func Execute(args []string, out, errOut io.Writer) int {
	cli.VersionPrinter = func(c *cli.Command) { fmt.Fprintf(out, "scratchy %s (%s)\n", version.Version, version.Commit) }
	configFlag := &cli.StringFlag{Name: "config", Aliases: []string{"c"}, Usage: "settings file (default: scratchy.hcl in ~/.config/scratchy or /etc/scratchy)"}
	root := &cli.Command{
		Name: "scratchy", Usage: "a web crawler made of NATS microservices", Version: version.Version,
		Writer: out, ErrWriter: errOut,
		Flags: []cli.Flag{
			&cli.StringFlag{Name: "server", Usage: "API server", Value: "http://127.0.0.1:7410", Sources: cli.EnvVars("SCRATCHY_SERVER")},
			&cli.StringFlag{Name: "token", Usage: "API token", Sources: cli.EnvVars("SCRATCHY_TOKEN")},
			&cli.StringFlag{Name: "nats", Usage: "NATS server", Value: "nats://127.0.0.1:7411", Sources: cli.EnvVars("SCRATCHY_NATS")},
			&cli.StringFlag{Name: "nats-token", Usage: "NATS token", Sources: cli.EnvVars("SCRATCHY_NATS_TOKEN")},
		},
		Commands: []*cli.Command{
			{
				Name: "serve", Usage: "run the microservices",
				Flags:  []cli.Flag{configFlag, &cli.StringSliceFlag{Name: "service", Aliases: []string{"s"}, Usage: "run only this service (repeatable): " + strings.Join(config.Services, ", ")}},
				Action: serve,
			},
			{
				Name: "mcp", Usage: "serve the API to AI agents over MCP on stdin and stdout",
				Action: func(ctx context.Context, c *cli.Command) error {
					return mcpserver.New(client(c), redial(func() (*natsctl.Admin, error) { return dial(c) }), version.Version).Run(ctx, &mcp.StdioTransport{})
				},
			},
			{
				Name: "submit", Usage: "start a job from a spec file", ArgsUsage: "<job.hcl | ->",
				Flags: []cli.Flag{&cli.BoolFlag{Name: "wait", Aliases: []string{"w"}, Usage: "wait for the job to finish"}},
				Action: func(ctx context.Context, c *cli.Command) error {
					name, src, err := source(c)
					if err != nil {
						return err
					}
					j, err := client(c).Submit(ctx, name, src)
					if err != nil {
						return err
					}
					fmt.Fprintln(out, j.ID)
					if !c.Bool("wait") {
						return nil
					}
					return wait(ctx, client(c), j.ID, errOut)
				},
			},
			{
				Name: "validate", Usage: "check a spec file without a server", ArgsUsage: "<job.hcl | ->",
				Action: func(_ context.Context, c *cli.Command) error {
					_, _, err := load(c)
					if err == nil {
						fmt.Fprintln(out, "ok")
					}
					return err
				},
			},
			{
				Name: "try", Usage: "fetch one page and show what a spec makes of it, without a server", ArgsUsage: "<job.hcl> [url]",
				Flags:  []cli.Flag{configFlag},
				Action: func(ctx context.Context, c *cli.Command) error { return try(ctx, c, out) },
			},
			{
				Name: "probe", Usage: "read the start of a page and show what it is, without a server", ArgsUsage: "<url>",
				Flags:  []cli.Flag{configFlag, &cli.StringFlag{Name: "bytes", Usage: "how much to read at most", Value: "64KB"}},
				Action: func(ctx context.Context, c *cli.Command) error { return probe(ctx, c, out) },
			},
			{
				Name: "jobs", Usage: "list jobs, newest first",
				Flags: []cli.Flag{&cli.IntFlag{Name: "limit", Value: 20}},
				Action: func(ctx context.Context, c *cli.Command) error {
					jobs, err := client(c).Jobs(ctx, "", c.Int("limit"))
					if err != nil {
						return err
					}
					w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
					fmt.Fprintln(w, "ID\tNAME\tSTATE\tDONE\tFAILED\tSKIPPED\tLEFT\tCREATED")
					for _, j := range jobs {
						s := j.Stats
						if s == nil {
							s = &model.Stats{}
						}
						fmt.Fprintf(w, "%s\t%s\t%s\t%d\t%d\t%d\t%d\t%s\n", j.ID, j.Spec.Name, j.State, s.Done, s.Failed, s.Skipped, s.Queued+s.InFlight, j.Created.Local().Format(time.DateTime))
					}
					return w.Flush()
				},
			},
			{
				Name: "status", Usage: "show a job as JSON", ArgsUsage: "<job>",
				Action: withJob(func(ctx context.Context, c *cli.Command, id string) error {
					j, err := client(c).Job(ctx, id)
					if err != nil {
						return err
					}
					return printJSON(out, j)
				}),
			},
			{
				Name: "items", Usage: "print a job's items as JSON lines", ArgsUsage: "<job>",
				Flags: []cli.Flag{
					&cli.StringFlag{Name: "extractor", Usage: "only the items of this extractor"},
					&cli.IntFlag{Name: "limit", Usage: "stop after this many (0: all)"},
				},
				Action: withJob(func(ctx context.Context, c *cli.Command, id string) error {
					enc := json.NewEncoder(out)
					enc.SetEscapeHTML(false)
					left := c.Int("limit")
					for after := uint64(0); ; {
						n := 1000
						if left > 0 {
							n = min(n, left)
						}
						items, err := client(c).Items(ctx, id, c.String("extractor"), after, n)
						if err != nil {
							return err
						}
						for _, it := range items {
							after = it.Seq
							if err := enc.Encode(it); err != nil {
								return err
							}
						}
						// Fewer than n come when they are large.
						if len(items) == 0 || (left > 0 && left == len(items)) {
							return nil
						}
						left -= min(left, len(items))
					}
				}),
			},
			control("pause", "stop fetching a job's pages", out),
			control("resume", "carry on with a paused job", out),
			control("cancel", "end a job", out),
			{
				Name: "delete", Usage: "delete a finished job and its items", ArgsUsage: "<job>",
				Action: withJob(func(ctx context.Context, c *cli.Command, id string) error { return client(c).Delete(ctx, id) }),
			},
			watch(out),
			domains(out),
			review(out),
			itemTypes(out),
			topics(out),
			stream(out),
			metadata(out),
			get(out, configFlag),
			crawl(out, errOut),
			sites(out),
			shared(out),
			natsCommand(out),
			saved(out, errOut),
			{
				Name: "services", Usage: "list the running microservices",
				Action: func(ctx context.Context, c *cli.Command) error {
					o, err := client(c).Services(ctx)
					if err != nil {
						return err
					}
					w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
					fmt.Fprintln(w, "SERVICE\tINSTANCE\tVERSION\tUP")
					for _, i := range o.Instances {
						fmt.Fprintf(w, "%s\t%s\t%s\t%s\n", i.Service, i.Instance, i.Version, time.Since(i.Started).Round(time.Second))
					}
					for _, m := range o.Missing {
						fmt.Fprintf(w, "%s\tnot running\t\t\n", m)
					}
					return w.Flush()
				},
			},
			{
				Name: "metrics", Usage: "show the metrics every service emits",
				Flags: []cli.Flag{&cli.StringFlag{Name: "service", Aliases: []string{"s"}, Usage: "only this service's"}},
				Action: func(ctx context.Context, c *cli.Command) error {
					l, err := client(c).Metrics(ctx, c.String("service"))
					if err != nil {
						return err
					}
					w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
					fmt.Fprintln(w, "METRIC\tINSTANCE\tLABELS\tVALUE")
					for _, v := range l {
						var labels []string
						for _, k := range slices.Sorted(maps.Keys(v.Labels)) {
							if k != "instance" && (k != "service" || !strings.HasPrefix(v.Name, "scratchy_"+v.Labels[k])) {
								labels = append(labels, k+"="+v.Labels[k])
							}
						}
						value := strconv.FormatFloat(v.Value, 'g', 6, 64)
						if v.Type == "histogram" {
							value = fmt.Sprintf("avg %.4g of %d", v.Value, v.Count)
						}
						fmt.Fprintf(w, "%s\t%s\t%s\t%s\n", v.Name, v.Labels["instance"], strings.Join(labels, " "), value)
					}
					return w.Flush()
				},
			},
			{
				Name: "dead", Usage: "show work that kept failing",
				Flags: []cli.Flag{&cli.BoolFlag{Name: "redrive", Usage: "try it again"}, &cli.StringFlag{Name: "job", Usage: "with --redrive, only this job's"}},
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Bool("redrive") {
						n, err := client(c).Redrive(ctx, c.String("job"))
						if err == nil {
							fmt.Fprintln(out, n.Redriven, "queued again")
							if n.Kept > 0 {
								fmt.Fprintln(out, n.Kept, "kept: their runs are cancelled, forgotten or just ending")
							}
						}
						return err
					}
					letters, err := client(c).Dead(ctx)
					if err != nil {
						return err
					}
					return printJSON(out, letters)
				},
			},
		},
	}
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if err := root.Run(ctx, args); err != nil {
		if !errors.Is(err, context.Canceled) {
			fmt.Fprintln(errOut, "error:", err)
		}
		return 1
	}
	return 0
}

func withJob(fn func(context.Context, *cli.Command, string) error) cli.ActionFunc {
	return func(ctx context.Context, c *cli.Command) error {
		if c.Args().Len() != 1 {
			return errors.New("give one job id")
		}
		return fn(ctx, c, c.Args().First())
	}
}

func domains(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "domains", Usage: "import lists of domains, to crawl with a job for each or to name in domain_lists",
		Commands: []*cli.Command{
			{
				Name: "import", Usage: "add the domains in a file, one to a line or the first column of a CSV", ArgsUsage: "<list> <file | ->",
				Flags: []cli.Flag{&cli.BoolFlag{Name: "replace", Usage: "drop what the list held before"}},
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Args().Len() != 2 {
						return errors.New("give a list name and a file")
					}
					_, text, err := read(c.Args().Get(1))
					if err != nil {
						return err
					}
					r, err := client(c).ImportDomains(ctx, c.Args().First(), text, c.Bool("replace"))
					if err != nil {
						return err
					}
					fmt.Fprintf(out, "%s: %d added, %d in all\n", r.List, r.Added, r.Total)
					if r.InvalidCount > 0 {
						fmt.Fprintf(out, "%d lines are not domains, such as %q\n", r.InvalidCount, r.Invalid[0])
					}
					return nil
				},
			},
			{
				Name: "crawl", Usage: "queue a job for each domain in a list; new ones are made after the job file, which has no start_urls", ArgsUsage: "<list> [file | -]",
				Flags: []cli.Flag{&cli.BoolFlag{Name: "replace", Usage: "write over the jobs that some domains have already"}},
				Action: func(ctx context.Context, c *cli.Command) error {
					if n := c.Args().Len(); n < 1 || n > 2 {
						return errors.New("give a list name, and a job file if you like")
					}
					var name, src string
					if f := c.Args().Get(1); f != "" {
						var err error
						if name, src, err = read(f); err != nil {
							return err
						}
					}
					r, err := client(c).CrawlDomains(ctx, c.Args().First(), name, src, c.Bool("replace"))
					if err == nil {
						fmt.Fprintf(out, "%d jobs, %d of them new, %d queued\n", r.Jobs, r.Saved, r.Queued)
					}
					return err
				},
			},
			{
				Name: "list", Usage: "show the lists, or one list's domains", ArgsUsage: "[list]",
				Action: func(ctx context.Context, c *cli.Command) error {
					if name := c.Args().First(); name != "" {
						l, err := client(c).Domains(ctx, name)
						for _, d := range l.Domains {
							fmt.Fprintln(out, d)
						}
						return err
					}
					lists, err := client(c).DomainLists(ctx)
					for _, l := range lists {
						fmt.Fprintf(out, "%s\t%d\n", l.Name, l.Count)
					}
					return err
				},
			},
			{
				Name: "delete", Usage: "remove a list", ArgsUsage: "<list>",
				Action: func(ctx context.Context, c *cli.Command) error {
					if c.Args().Len() != 1 {
						return errors.New("give one list name")
					}
					return client(c).DeleteDomains(ctx, c.Args().First())
				},
			},
		},
	}
}

func control(action, usage string, out io.Writer) *cli.Command {
	return &cli.Command{
		Name: action, Usage: usage, ArgsUsage: "<job>",
		Action: withJob(func(ctx context.Context, c *cli.Command, id string) error {
			j, err := client(c).Control(ctx, id, action)
			if err == nil {
				fmt.Fprintln(out, j.ID, j.State)
			}
			return err
		}),
	}
}

func source(c *cli.Command) (name, src string, err error) {
	path := c.Args().First()
	if path == "" {
		return "", "", errors.New("give a job file, or - for standard input")
	}
	return read(path)
}

func read(path string) (name, text string, err error) {
	var b []byte
	if path == "-" {
		name = "stdin"
		b, err = io.ReadAll(os.Stdin)
	} else {
		name = filepath.Base(path)
		b, err = os.ReadFile(path)
	}
	return name, string(b), err
}

func load(c *cli.Command) (model.Spec, *extract.Rules, error) {
	name, src, err := source(c)
	if err != nil {
		return model.Spec{}, nil, err
	}
	spec, err := extract.Resolve(name, []byte(src), standards.Library)
	if err != nil {
		return spec, nil, err
	}
	rules, err := extract.Compile(&spec)
	return spec, rules, err
}

func try(ctx context.Context, c *cli.Command, out io.Writer) error {
	spec, rules, err := load(c)
	if err != nil {
		return err
	}
	url := c.Args().Get(1)
	if url == "" {
		if len(spec.StartURLs) == 0 {
			return errors.New("give a URL: the spec has no start_urls")
		}
		url = spec.StartURLs[0]
	}
	cfg, err := config.Load(c.String("config"), userAgent())
	if err != nil {
		return err
	}
	tried, err := downloader.Preview(ctx, cfg, spec, rules, url)
	if err != nil {
		return err
	}
	return printJSON(out, tried)
}

func probe(ctx context.Context, c *cli.Command, out io.Writer) error {
	n, err := model.ParseSize(c.String("bytes"))
	if err != nil {
		return fmt.Errorf("bytes: %w", err)
	}
	page := c.Args().First()
	if page == "" {
		return errors.New("give a URL")
	}
	if !strings.Contains(page, "://") {
		page = "https://" + page + "/"
	}
	cfg, err := config.Load(c.String("config"), userAgent())
	if err != nil {
		return err
	}
	p, err := downloader.Probe(ctx, cfg, downloaderclient.Probe{URL: page, Bytes: n})
	if err != nil {
		return err
	}
	return printJSON(out, p)
}

func printJSON(out io.Writer, v any) error {
	enc := json.NewEncoder(out)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", "  ")
	return enc.Encode(v)
}

// progress is a job's state and counts on one line.
func progress(j model.JobView) string {
	s := j.Stats
	if s == nil {
		return string(j.State)
	}
	return fmt.Sprintf("%s: %d done, %d failed, %d skipped, %d left", j.State, s.Done, s.Failed, s.Skipped, s.Queued+s.InFlight)
}

func wait(ctx context.Context, c *apiclient.Client, id string, errOut io.Writer) error {
	last := ""
	for {
		j, err := c.Job(ctx, id)
		if err != nil {
			return err
		}
		if line := progress(j); line != last {
			fmt.Fprintln(errOut, line)
			last = line
		}
		switch {
		case j.State == model.Completed:
			return nil
		case j.State.Terminal() || j.State == model.Paused:
			return fmt.Errorf("job %s is %s: %s", id, j.State, j.Reason)
		}
		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(time.Second):
		}
	}
}

func serve(ctx context.Context, c *cli.Command) error {
	reload := make(chan struct{}, 1)
	hup := make(chan os.Signal, 1)
	signal.Notify(hup, syscall.SIGHUP)
	defer signal.Stop(hup)
	go func() {
		for range hup {
			select {
			case reload <- struct{}{}:
			default:
			}
		}
	}()
	return Serve(ctx, c.String("config"), nil, reload, c.StringSlice("service")...)
}

// Serve runs the services with the settings of a file, or without a path of the usual one.
// Those named here replace the ones it names. Without a logger they write to stderr.
func Serve(ctx context.Context, file string, log *slog.Logger, reload <-chan struct{}, services ...string) error {
	cfg, err := config.Load(file, userAgent(), services...)
	if err != nil {
		return err
	}
	if log == nil {
		var level slog.Level
		if err := level.UnmarshalText([]byte(cfg.LogLevel)); err != nil {
			return fmt.Errorf("log_level: %w", err)
		}
		log = slog.New(slog.NewTextHandler(os.Stderr, &slog.HandlerOptions{Level: level}))
	}
	return app.Run(ctx, cfg, version.Version, log, reload)
}
