// Package version holds build information set by the linker.
package version

// Set with -ldflags "-X".
var (
	Version = "dev"
	Commit  = "none"
)
