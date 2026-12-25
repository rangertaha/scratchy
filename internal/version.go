// Package internal holds build information set by the linker.
package internal

// Set with -ldflags "-X".
var (
	VERSION = "dev"
	COMMIT  = "none"
)
