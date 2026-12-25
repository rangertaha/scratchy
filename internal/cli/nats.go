package cli

import (
	"context"
	"errors"
	"fmt"
	"io"
	"os"
	"sync"
	"text/tabwriter"
	"time"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/natsctl"
	analyzerclient "github.com/rangertaha/scratchy/internal/services/analyzer/client"
	jobclient "github.com/rangertaha/scratchy/internal/services/job/client"
)

func dial(c *cli.Command) (*natsctl.Admin, error) {
	token := c.String("nats-token")
	if token == "" {
		token = c.String("token") // the server's default too
	}
	return natsctl.Dial(c.String("nats"), token)
}

// redial keeps the connection dial makes, and makes another once it is closed.
// A failure is not kept: the server may start later.
func redial(dial func() (*natsctl.Admin, error)) func() (*natsctl.Admin, error) {
	var mu sync.Mutex
	var a *natsctl.Admin
	return func() (*natsctl.Admin, error) {
		mu.Lock()
		defer mu.Unlock()
		if a != nil && !a.Closed() {
			return a, nil
		}
		var err error
		a, err = dial()
		return a, err
	}
}

// onNATS runs fn with a connection and exactly n arguments.
func onNATS(n int, fn func(ctx context.Context, c *cli.Command, a *natsctl.Admin, args []string) error) cli.ActionFunc {
	return func(ctx context.Context, c *cli.Command) error {
		if c.Args().Len() != n {
			return fmt.Errorf("usage: scratchy nats %s %s", c.FullName(), c.ArgsUsage)
		}
		a, err := dial(c)
		if err != nil {
			return err
		}
		defer a.Close()
		return fn(ctx, c, a, c.Args().Slice())
	}
}

func watch(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "watch", Usage: "follow a job live, over NATS", ArgsUsage: "<job>",
		Action: withJob(func(ctx context.Context, c *cli.Command, id string) error {
			a, err := dial(c)
			if err != nil {
				return err
			}
			defer a.Close()
			var end model.JobView
			last := ""
			err = jobclient.Follow(ctx, a, id, func(j model.JobView, e *analyzerclient.Event) error {
				end = j
				if e != nil {
					fmt.Fprintf(out, "  %-9s %s", e.Kind, e.Host)
					if e.Kind == analyzerclient.Fetched {
						fmt.Fprintf(out, " depth=%d status=%d bytes=%d %dms", e.Depth, e.Status, e.Bytes, e.Millis)
						if e.Cached {
							fmt.Fprint(out, " cached")
						}
					}
					if e.Item != "" {
						fmt.Fprint(out, " "+e.Item)
					}
					if e.Error != "" {
						fmt.Fprint(out, " "+e.Error)
					}
					fmt.Fprintln(out)
					return nil
				}
				if line := progress(j); line != last {
					fmt.Fprintln(out, line)
					last = line
				}
				return nil
			})
			if err == nil && end.State != model.Completed {
				err = fmt.Errorf("job %s is %s: %s", id, end.State, end.Reason)
			}
			return err
		}),
	}
}

func size(n uint64) string {
	const unit = 1024
	if n < unit {
		return fmt.Sprintf("%d B", n)
	}
	f, u := float64(n), 0
	for ; f >= unit && u < 4; u++ {
		f /= unit
	}
	return fmt.Sprintf("%.1f %ciB", f, " KMGT"[u])
}

func natsCommand(out io.Writer) *cli.Command {
	force := &cli.BoolFlag{Name: "force", Aliases: []string{"f"}, Usage: "do it; without this nothing is changed"}
	table := func(head string, rows func(w io.Writer)) error {
		w := tabwriter.NewWriter(out, 0, 4, 2, ' ', 0)
		fmt.Fprintln(w, head)
		rows(w)
		return w.Flush()
	}
	show := func(m natsctl.Message) {
		seq := ""
		if m.Seq > 0 {
			seq = fmt.Sprintf("#%d ", m.Seq)
		}
		fmt.Fprintf(out, "%s%s %s (%s)\n%s\n\n", seq, m.Time.Local().Format(time.DateTime), m.Subject, size(uint64(m.Size)), m.Data)
	}
	return &cli.Command{
		Name: "nats", Usage: "look into and manage the NATS server",
		Commands: []*cli.Command{
			{Name: "info", Usage: "show the server and what it stores", Action: onNATS(0, func(ctx context.Context, _ *cli.Command, a *natsctl.Admin, _ []string) error {
				i, err := a.Info(ctx)
				if err != nil {
					return err
				}
				return printJSON(out, i)
			})},
			{Name: "stream", Aliases: []string{"s"}, Usage: "manage streams", Commands: []*cli.Command{
				{Name: "ls", Usage: "list the streams", Action: onNATS(0, func(ctx context.Context, _ *cli.Command, a *natsctl.Admin, _ []string) error {
					l, err := a.Streams(ctx)
					if err != nil {
						return err
					}
					return table("STREAM\tMESSAGES\tSIZE\tCONSUMERS\tREPLICAS\tMAX AGE", func(w io.Writer) {
						for _, s := range l {
							fmt.Fprintf(w, "%s\t%d\t%s\t%d\t%d\t%s\n", s.Name, s.Messages, size(s.Bytes), s.Consumers, s.Replicas, s.MaxAge)
						}
					})
				})},
				{Name: "info", Usage: "show one stream", ArgsUsage: "<stream>", Action: onNATS(1, func(ctx context.Context, _ *cli.Command, a *natsctl.Admin, args []string) error {
					l, err := a.Streams(ctx)
					if err != nil {
						return err
					}
					for _, s := range l {
						if s.Name == args[0] {
							return printJSON(out, s)
						}
					}
					return fmt.Errorf("no stream %q", args[0])
				})},
				{
					Name: "view", Usage: "show the newest messages without taking them", ArgsUsage: "<stream>",
					Flags: []cli.Flag{&cli.IntFlag{Name: "last", Usage: "how many", Value: 10}},
					Action: onNATS(1, func(ctx context.Context, c *cli.Command, a *natsctl.Admin, args []string) error {
						l, err := a.Last(ctx, args[0], c.Int("last"))
						for _, m := range l {
							show(m)
						}
						return err
					}),
				},
				{
					Name: "purge", Usage: "delete a stream's messages; jobs that need them never finish", ArgsUsage: "<stream>",
					Flags: []cli.Flag{force, &cli.StringFlag{Name: "subject", Usage: "only the messages on this subject"}},
					Action: onNATS(1, func(ctx context.Context, c *cli.Command, a *natsctl.Admin, args []string) error {
						if !c.Bool("force") {
							return errors.New("this deletes messages for good; add --force to do it")
						}
						n, err := a.Purge(ctx, args[0], c.String("subject"))
						if err == nil {
							fmt.Fprintln(out, n, "deleted")
						}
						return err
					}),
				},
			}},
			{Name: "consumer", Aliases: []string{"c"}, Usage: "look at consumers", Commands: []*cli.Command{
				{Name: "ls", Usage: "list a stream's consumers and how far behind they are", ArgsUsage: "<stream>", Action: onNATS(1, func(ctx context.Context, _ *cli.Command, a *natsctl.Admin, args []string) error {
					l, err := a.Consumers(ctx, args[0])
					if err != nil {
						return err
					}
					return table("CONSUMER\tPENDING\tUNACKED\tREDELIVERED\tWAITING\tFILTER", func(w io.Writer) {
						for _, c := range l {
							fmt.Fprintf(w, "%s\t%d\t%d\t%d\t%d\t%s\n", c.Name, c.Pending, c.Unacked, c.Redelivered, c.Waiting, c.Filter)
						}
					})
				})},
			}},
			{Name: "kv", Usage: "manage key/value buckets", Commands: []*cli.Command{
				{
					Name: "ls", Usage: "list the buckets, or a bucket's keys", ArgsUsage: "[bucket]",
					Action: func(ctx context.Context, c *cli.Command) error {
						a, err := dial(c)
						if err != nil {
							return err
						}
						defer a.Close()
						var l []string
						if b := c.Args().First(); b == "" {
							l, err = a.Buckets(ctx)
						} else {
							l, _, err = a.Keys(ctx, b, -1)
						}
						for _, k := range l {
							fmt.Fprintln(out, k)
						}
						return err
					},
				},
				{Name: "get", Usage: "print a value", ArgsUsage: "<bucket> <key>", Action: onNATS(2, func(ctx context.Context, _ *cli.Command, a *natsctl.Admin, args []string) error {
					v, err := a.Get(ctx, args[0], args[1])
					if err == nil {
						_, err = out.Write(append(v, '\n'))
					}
					return err
				})},
				{Name: "put", Usage: "set a value", ArgsUsage: "<bucket> <key> <value>", Flags: []cli.Flag{force}, Action: onNATS(3, func(ctx context.Context, c *cli.Command, a *natsctl.Admin, args []string) error {
					if !c.Bool("force") {
						return errors.New("the services rely on what is stored here; add --force to change it")
					}
					return a.Put(ctx, args[0], args[1], []byte(args[2]))
				})},
				{Name: "del", Usage: "delete a key", ArgsUsage: "<bucket> <key>", Flags: []cli.Flag{force}, Action: onNATS(2, func(ctx context.Context, c *cli.Command, a *natsctl.Admin, args []string) error {
					if !c.Bool("force") {
						return errors.New("the services rely on what is stored here; add --force to delete it")
					}
					return a.Delete(ctx, args[0], args[1])
				})},
			}},
			{Name: "sub", Usage: "print messages as they pass", ArgsUsage: "<subject>", Action: onNATS(1, func(ctx context.Context, _ *cli.Command, a *natsctl.Admin, args []string) error {
				return a.Subscribe(ctx, func(m natsctl.Message) bool { show(m); return true }, args[0])
			})},
			{Name: "pub", Usage: "send a message", ArgsUsage: "<subject> <data | ->", Action: onNATS(2, func(_ context.Context, _ *cli.Command, a *natsctl.Admin, args []string) error {
				data, err := payload(args[1])
				if err != nil {
					return err
				}
				return a.Publish(args[0], data)
			})},
			{Name: "request", Usage: "send a message and print the answer", ArgsUsage: "<subject> <data | ->", Action: onNATS(2, func(ctx context.Context, _ *cli.Command, a *natsctl.Admin, args []string) error {
				data, err := payload(args[1])
				if err != nil {
					return err
				}
				ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
				defer cancel()
				answer, err := a.Request(ctx, args[0], data)
				if err == nil {
					_, err = out.Write(append(answer, '\n'))
				}
				return err
			})},
		},
	}
}

func payload(arg string) ([]byte, error) {
	if arg == "-" {
		return io.ReadAll(os.Stdin)
	}
	return []byte(arg), nil
}
