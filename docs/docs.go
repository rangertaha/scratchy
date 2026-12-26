// Package docs holds the documentation, which AI agents can read too.
package docs

import _ "embed"

// Jobs says how to write a job.
//
//go:embed jobs.md
var Jobs string

// Types says what item types and topics are.
//
//go:embed types.md
var Types string

// Running says how to run, check and improve a job.
//
//go:embed running.md
var Running string

// Extending says how to add to scratchy.
//
//go:embed extending.md
var Extending string

// Deploy says how to run a server.
//
//go:embed deploy.md
var Deploy string

// Implementation walks through the code.
//
//go:embed implementation.md
var Implementation string

// Architecture describes the services.
//
//go:embed architecture.md
var Architecture string
