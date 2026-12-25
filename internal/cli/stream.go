package cli

import (
	"context"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"time"

	"github.com/urfave/cli/v3"

	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
)

func stream(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "stream", Usage: "print items as JSON lines while they are stored, of all jobs or of some",
		Flags: []cli.Flag{
			&cli.StringSliceFlag{Name: "job", Aliases: []string{"j"}, Usage: "a job by name, or a run by id; may be given more than once"},
			&cli.StringSliceFlag{Name: "type", Aliases: []string{"t"}, Usage: "a kind of item, such as article; may be given more than once"},
			&cli.BoolFlag{Name: "all", Usage: "start with the items there are"},
			&cli.StringFlag{Name: "after", Usage: "start after the item with this seq"},
			&cli.BoolFlag{Name: "stop", Usage: "stop when there are no more, instead of waiting for new ones"},
			&cli.BoolFlag{Name: "data", Usage: "print only what the items hold"},
		},
		Action: func(ctx context.Context, c *cli.Command) error {
			enc := json.NewEncoder(out)
			enc.SetEscapeHTML(false)
			s := apiclient.Stream{Jobs: c.StringSlice("job"), Types: c.StringSlice("type"), After: c.String("after"), Stop: c.Bool("stop")}
			if s.After == "" && (c.Bool("all") || s.Stop) {
				s.After = "0"
			}
			for wait := time.Second; ; {
				got := false
				err := client(c).Stream(ctx, &s, func(i model.FeedItem) error {
					got = true
					if c.Bool("data") {
						return enc.Encode(i.Data)
					}
					return enc.Encode(i)
				})
				// The server's answer is final, and so is an output that is gone.
				if err == nil || ctx.Err() != nil || !apiclient.Lost(err) {
					if ctx.Err() != nil {
						return nil
					}
					return err
				}
				if got {
					wait = time.Second
				}
				fmt.Fprintf(os.Stderr, "%v; trying again in %s\n", err, wait)
				select {
				case <-ctx.Done():
					return nil
				case <-time.After(wait):
				}
				wait = min(2*wait, 30*time.Second)
			}
		},
	}
}
