// Command scratchy is a web crawler made of microservices that talk over NATS.
package main

import (
	"os"

	"github.com/rangertaha/scratchy/internal/cli"
)

func main() { os.Exit(cli.Execute(os.Args, os.Stdout, os.Stderr)) }
