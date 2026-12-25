package cli

import (
	"bytes"
	"context"
	"io"
	"os"

	"github.com/urfave/cli/v3"
)

func file(out io.Writer) *cli.Command {
	return &cli.Command{
		Name: "file", Usage: "show a downloaded file and the items that have it", ArgsUsage: "<id>",
		Action: func(ctx context.Context, c *cli.Command) error {
			f, err := client(c).File(ctx, c.Args().First())
			if err != nil {
				return err
			}
			return printJSON(out, f)
		},
		Commands: []*cli.Command{{
			Name: "get", Usage: "write what a file holds to a file or to the output", ArgsUsage: "<id>",
			Flags: []cli.Flag{
				&cli.StringFlag{Name: "output", Aliases: []string{"o"}, Usage: "file to write; it must not exist"},
				&cli.BoolFlag{Name: "thumbnail", Usage: "the small version of an image"},
			},
			Action: func(ctx context.Context, c *cli.Command) error {
				var b bytes.Buffer
				if err := client(c).Content(ctx, c.Args().First(), c.Bool("thumbnail"), &b); err != nil {
					return err
				}
				name := c.String("output")
				if name == "" {
					_, err := out.Write(b.Bytes())
					return err
				}
				f, err := os.OpenFile(name, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
				if err != nil {
					return err
				}
				if _, err := f.Write(b.Bytes()); err != nil {
					_ = f.Close()
					return err
				}
				return f.Close()
			},
		}},
	}
}
