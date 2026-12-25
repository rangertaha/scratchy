package cli

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"slices"
	"strings"
	"time"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
	downloaderclient "github.com/rangertaha/scratchy/internal/services/downloader/client"
	downloader "github.com/rangertaha/scratchy/internal/services/downloader/service"
	"github.com/rangertaha/scratchy/internal/standards"
)

func typeFlag() cli.Flag {
	return &cli.StringSliceFlag{Name: "type", Aliases: []string{"t"}, Value: []string{"web_page"}, Usage: "what to look for, such as article or schema:Hotel; may be given more than once"}
}

// addresses makes URLs of the arguments, which can be domains too.
func addresses(c *cli.Command) ([]string, error) {
	out := slices.Clone(c.Args().Slice())
	if len(out) == 0 {
		return nil, errors.New("give a URL or a domain")
	}
	for i, a := range out {
		if !strings.Contains(a, "://") {
			out[i] = "https://" + a
		}
	}
	return out, nil
}

func get(out io.Writer, config cli.Flag) *cli.Command {
	return &cli.Command{
		Name: "get", Usage: "get the items of a type from single pages, without following links", ArgsUsage: "<url>...",
		Flags: []cli.Flag{typeFlag(), renderFlag(), config},
		Action: func(ctx context.Context, c *cli.Command) error {
			urls, err := addresses(c)
			if err != nil {
				return err
			}
			enc := json.NewEncoder(out)
			enc.SetEscapeHTML(false)
			enc.SetIndent("", "  ")
			for _, u := range urls {
				page, err := onePage(ctx, c, u)
				if err != nil {
					return fmt.Errorf("%s: %w", u, err)
				}
				if page.Location != "" {
					return fmt.Errorf("%s leads to %s", u, page.Location)
				}
				if page.Status >= 400 {
					return fmt.Errorf("%s: the site answered with status %d", u, page.Status)
				}
				page.Records = slices.DeleteFunc(page.Records, func(r downloaderclient.Record) bool { return len(r.Missing) > 0 })
				if len(page.Records) == 0 {
					return fmt.Errorf("%s: no %s on this page", u, strings.Join(c.StringSlice("type"), " or "))
				}
				for _, r := range page.Records {
					if err := enc.Encode(r.Values); err != nil {
						return err
					}
				}
			}
			return nil
		},
	}
}

// onePage has the server look at a page. When none is running it is done here,
// with the types that come with scratchy.
func onePage(ctx context.Context, c *cli.Command, u string) (downloaderclient.Tried, error) {
	var none downloaderclient.Tried
	names := c.StringSlice("type")
	d, err := client(c).Draft(ctx, "", []string{u}, names)
	if err == nil {
		d.Spec.Settings.Render = c.String("render")
		return client(c).Try(ctx, "job.hcl", string(model.EncodeSpec(d.Spec)), u)
	}
	if !errors.As(err, new(*net.OpError)) {
		return none, err
	}
	known, err := model.FirstTypes()
	if err != nil {
		return none, err
	}
	var types []model.ItemType
	for _, name := range names {
		if strings.Contains(name, ":") {
			t, err := standards.All().ItemType(name, false)
			if err != nil {
				return none, err
			}
			t.Name = name
			types = append(types, t)
			continue
		}
		i := slices.IndexFunc(known, func(t model.ItemType) bool { return t.Name == name })
		if i < 0 {
			return none, fmt.Errorf("no type %q comes with scratchy, and there is no server to ask for others", name)
		}
		types = append(types, known[i])
	}
	if d, err = model.Draft("", []string{u}, types); err != nil {
		return none, err
	}
	spec, err := extract.Resolve("job.hcl", []byte(d.Source), standards.Library)
	if err != nil {
		return none, err
	}
	rules, err := extract.Compile(&spec)
	if err != nil {
		return none, err
	}
	cfg, err := config.Load(c.String("config"), userAgent())
	if err != nil {
		return none, err
	}
	return downloader.Preview(ctx, cfg, spec, rules, u)
}

func crawl(out, errOut io.Writer) *cli.Command {
	return &cli.Command{
		Name: "crawl", Usage: "crawl a site for items of a type and print them as JSON lines", ArgsUsage: "<url | domain>...",
		Flags: []cli.Flag{
			typeFlag(),
			&cli.IntFlag{Name: "pages", Aliases: []string{"n"}, Value: 100, Usage: "stop after this many pages (0: no limit)"},
			&cli.IntFlag{Name: "depth", Value: 3, Usage: "how many links away from the start to go (0: no limit)"},
			&cli.StringFlag{Name: "bytes", Usage: "stop after downloading this much, such as 500MB"},
			renderFlag(),
			&cli.StringFlag{Name: "save", Usage: "keep the job under this name, to run again and improve"},
			&cli.BoolFlag{Name: "data", Usage: "print only what the items hold"},
			&cli.BoolFlag{Name: "detach", Usage: "print the job's id and leave it running"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			urls, err := addresses(c)
			if err != nil {
				return err
			}
			api := client(c)
			d, err := api.Draft(ctx, c.String("save"), urls, c.StringSlice("type"))
			if err != nil {
				return err
			}
			d.Spec.Settings.PageLimit, d.Spec.Settings.DepthLimit = new(c.Int("pages")), new(c.Int("depth"))
			d.Spec.Settings.ByteLimit = c.String("bytes")
			d.Spec.Settings.Render = c.String("render")
			src := string(model.EncodeSpec(d.Spec))
			var job model.Job
			if c.String("save") == "" {
				job, err = api.Submit(ctx, "job.hcl", src)
			} else if _, err = api.Save(ctx, "job.hcl", src); err == nil {
				job, err = api.Run(ctx, d.Spec.Name)
			}
			if err != nil {
				return err
			}
			if c.Bool("detach") {
				fmt.Fprintln(out, job.ID)
				return nil
			}
			fmt.Fprintf(errOut, "job %s\n", job.ID)
			err = follow(ctx, api, job.ID, c.Bool("data"), out, errOut)
			if ctx.Err() != nil {
				fmt.Fprintf(errOut, "the job goes on; scratchy cancel %s ends it\n", job.ID)
				return nil
			}
			return err
		},
	}
}

// follow prints the items of a job until it is done.
func follow(ctx context.Context, api *apiclient.Client, id string, data bool, out, errOut io.Writer) error {
	enc := json.NewEncoder(out)
	enc.SetEscapeHTML(false)
	seen := map[uint64]bool{}
	s := apiclient.Stream{Jobs: []string{id}, After: "0", Stop: true}
	show := func(i model.FeedItem) error {
		if seen[i.Seq] {
			return nil
		}
		seen[i.Seq] = true
		if data {
			return enc.Encode(i.Data)
		}
		return enc.Encode(i)
	}
	for last := ""; ; {
		j, err := api.Job(ctx, id)
		if err != nil {
			return err
		}
		if j.State.Terminal() || j.State == model.Paused {
			s.After = "0" // some may have been stored out of order
		}
		if err := api.Stream(ctx, &s, show); err != nil {
			return err
		}
		if line := fmt.Sprintf("%s, %d items", progress(j), len(seen)); line != last {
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

func renderFlag() cli.Flag {
	return &cli.StringFlag{Name: "render", Value: model.RenderAuto, Usage: "open pages in a browser: auto (those that are empty without), always or never"}
}
