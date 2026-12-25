// Package docs holds the documentation, which AI agents can read too.
package docs

import _ "embed"

// Jobs says how to write a job.
//
//go:embed jobs.md
var Jobs string

// Implementation walks through the code.
//
//go:embed implementation.md
var Implementation string

// Architecture describes the services.
//
//go:embed architecture.md
var Architecture string
