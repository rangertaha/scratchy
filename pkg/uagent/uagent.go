// Package uagent holds the user agents of browsers, one to a line. Those in
// browsers.txt and mobile.txt are from github.com/rangertaha/uagent (MIT) and
// date from 2014 and before.
package uagent

import (
	_ "embed"
	"strings"
	"sync"
)

//go:embed browsers.txt
var browsers string

//go:embed mobile.txt
var mobile string

//go:embed recent.txt
var recent string

// Browsers returns the user agents of desktop browsers.
var Browsers = sync.OnceValue(func() []string { return lines(browsers) })

// Mobile returns those of phones and tablets.
var Mobile = sync.OnceValue(func() []string { return lines(mobile) })

// Recent returns a few of browsers as of 2025.
var Recent = sync.OnceValue(func() []string { return lines(recent) })

func lines(s string) []string { return strings.Split(strings.TrimSpace(s), "\n") }
