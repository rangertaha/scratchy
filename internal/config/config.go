// Package config reads the daemon's settings.
package config

import (
	"errors"
	"fmt"
	"net"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"slices"
	"strings"
	"time"

	"github.com/hashicorp/hcl/v2"
	"github.com/hashicorp/hcl/v2/gohcl"
	"github.com/hashicorp/hcl/v2/hclsimple"
	"github.com/hashicorp/hcl/v2/hclsyntax"
	"github.com/zclconf/go-cty/cty"

	"github.com/rangertaha/scratchy/internal/model"
)

// Services are the microservices, in the order they start.
var Services = []string{
	"manager", "instrumentation", "store", "job", "operator", "exporter",
	"pipeline", "htmlspider", "xmlspider", "webdriver", "downloader", "scheduler", "embedder", "api",
}

// added are the services that a program of someone else brought.
var added []string

// AddService makes the name of a service known, before Load.
func AddService(name string) error {
	if err := free(name); err != nil {
		return err
	}
	Services, added = append(Services, name), append(added, name)
	return nil
}

// free reports whether a new service can have the name.
func free(name string) error {
	if !regexp.MustCompile(`^[a-z][a-z0-9_-]*$`).MatchString(name) {
		return fmt.Errorf("service %q: use lower-case letters, digits, - and _", name)
	}
	if slices.Contains(Services, name) {
		return fmt.Errorf("there already is a service %q", name)
	}
	return nil
}

// Joining are the settings of a program that runs one service of its own beside a
// scratchy that runs elsewhere.
func Joining(url, token, name string) (*Config, error) {
	if err := free(name); err != nil {
		return nil, err
	}
	if url == "" {
		return nil, errors.New("give the URL of scratchy's NATS server, such as nats://127.0.0.1:7411")
	}
	c := &Config{NATS: &NATS{URL: url, Token: token}, Services: []string{name}, joined: name}
	return c, c.Finish("")
}

// Own returns those services of c that were added.
func (c *Config) Own() (names []string) {
	for _, s := range c.Services {
		if s == c.joined || slices.Contains(added, s) {
			names = append(names, s)
		}
	}
	return names
}

// Service returns the settings of an added service, which are empty without a block.
func (c *Config) Service(name string) *Backend {
	for _, b := range c.Blocks {
		if b.Type == name {
			return b
		}
	}
	return &Backend{Type: name}
}

// Config is the daemon's settings.
type Config struct {
	DataDir string `hcl:"data_dir,optional"`
	// JobsDir holds job specs that are submitted when the service starts.
	JobsDir string `hcl:"jobs_dir,optional"`
	// TypesDir holds item types, which are read before the jobs.
	TypesDir string `hcl:"types_dir,optional"`
	// TopicsDir holds topics to add to those of IPTC. It is read once, at the
	// start.
	TopicsDir string   `hcl:"topics_dir,optional"`
	LogLevel  string   `hcl:"log_level,optional"`
	Services  []string `hcl:"services,optional"`
	API       *API     `hcl:"api,block"`
	NATS      *NATS    `hcl:"nats,block"`
	Database  *Backend `hcl:"database,block"`
	Storage   *Backend `hcl:"storage,block"`
	// Embedding is what makes vectors of texts.
	Embedding *Backend `hcl:"embedding,block"`
	// Cache is where downloaded pages are kept for the next run.
	Cache      *Backend    `hcl:"cache,block"`
	WebDriver  *WebDriver  `hcl:"webdriver,block"`
	Downloader *Downloader `hcl:"downloader,block"`
	Scheduler  *Scheduler  `hcl:"scheduler,block"`
	Workers    *Workers    `hcl:"workers,block"`
	Operator   *Operator   `hcl:"operator,block"`
	// Blocks are the settings of services that were added.
	Blocks []*Backend `hcl:"service,block"`
	// Middleware is the code that runs around what the services do.
	Middleware []*Middleware `hcl:"middleware,block"`

	joined string // the service of Joining
}

// API is the HTTP server.
type API struct {
	Listen string `hcl:"listen,optional"`
	Token  string `hcl:"token,optional"`
	// Origins are web sites whose pages may call the API, such as
	// "https://review.example.com".
	Origins []string `hcl:"origins,optional"`
}

// NATS is either an external server (url) or one run inside the daemon.
type NATS struct {
	URL   string `hcl:"url,optional"`
	Token string `hcl:"token,optional"`
	// Listen is where the built-in server takes connections, or Off.
	Listen     string   `hcl:"listen,optional"`
	ServerName string   `hcl:"server_name,optional"`
	Replicas   int      `hcl:"replicas,optional"`
	Cluster    *Cluster `hcl:"cluster,block"`
	// Items says how many of them are kept.
	Items *Items `hcl:"items,block"`
	// Join is set when all services here are added ones: they use the streams and
	// buckets of scratchy as they are.
	Join bool
}

// Items limits what is kept of what jobs extract. The oldest go first.
type Items struct {
	Age  string `hcl:"age,optional"`
	Size string `hcl:"size,optional"`
	// Unset is without a block. A stream that is there keeps its limits then.
	Unset bool
}

// Limits are Age and Size parsed, 0 for none; Finish has checked them.
func (i *Items) Limits() (age time.Duration, size int64) {
	if i == nil {
		return 0, 0
	}
	age, _ = time.ParseDuration(i.Age)
	size, _ = model.ParseSize(i.Size)
	return age, size
}

// Off as an address to listen on means none.
const Off = "off"

// Cluster joins embedded NATS servers together.
type Cluster struct {
	Name   string   `hcl:"name"`
	Listen string   `hcl:"listen"`
	Routes []string `hcl:"routes"`
}

// WebDriver are the settings of the webdriver service.
type WebDriver struct {
	// Browser is chrome or firefox; by default the first that is installed with
	// its driver. Chrome is Chromium too.
	Browser string `hcl:"browser,optional"`
	// Driver and Binary are the programs, if they are not in the PATH.
	Driver string `hcl:"driver,optional"`
	Binary string `hcl:"binary,optional"`
	// Args are more arguments for the browser.
	Args []string `hcl:"args,optional"`
	// Pages is how many are open at once, each in a browser of its own.
	Pages int `hcl:"pages,optional"`
	// Timeout is how long a page may take to load.
	Timeout string `hcl:"timeout,optional"`
}

// Wait is Timeout parsed.
func (w *WebDriver) Wait() time.Duration { d, _ := time.ParseDuration(w.Timeout); return d }

// Backend is a block that picks one of several implementations by its label,
// as in database "postgres" { ... }. The implementation reads the body, so
// each has settings of its own.
type Backend struct {
	Type string   `hcl:"type,label"`
	Body hcl.Body `hcl:",remain"`
}

// Decode reads the block's settings into v, which has hcl tags.
func (b *Backend) Decode(v any) error {
	body := b.Body
	if body == nil {
		body = hcl.EmptyBody()
	}
	if d := gohcl.DecodeBody(body, environ(), v); d.HasErrors() {
		return d
	}
	return nil
}

// Stages are where middlewares run, in the order a page meets them.
var Stages = []string{"api", "job", "scheduler", "downloader", "spider", "pipeline", "exporter"}

// Middleware is a block that puts a registered middleware to work, as in
// middleware "downloader" "headers" { ... }.
type Middleware struct {
	Stage string `hcl:"stage,label"`
	Name  string `hcl:"name,label"`
	// Order places it among the stage's others: the lowest comes first.
	Order *int `hcl:"order,optional"`
	// Jobs limits it to the jobs whose name matches a pattern, like news-*.
	Jobs []string `hcl:"jobs,optional"`
	Body hcl.Body `hcl:",remain"`
}

// Place is the block's order, 500 unless it has one.
func (m *Middleware) Place() int {
	if m.Order == nil {
		return 500
	}
	return *m.Order
}

// Decode reads the block's own settings into v, which has hcl tags.
func (m *Middleware) Decode(v any) error { return (&Backend{Body: m.Body}).Decode(v) }

// Downloader is how pages are fetched.
type Downloader struct {
	// Type is the registered downloader to use, "http" by default.
	Type         string `hcl:"type,optional"`
	UserAgent    string `hcl:"user_agent,optional"`
	Timeout      string `hcl:"timeout,optional"`
	MaxBody      int64  `hcl:"max_body,optional"`
	AllowPrivate bool   `hcl:"allow_private,optional"`
}

// Scheduler is how the pages of a job are ordered.
type Scheduler struct {
	// Queue is the registered order to use, "priority" by default.
	Queue string `hcl:"queue,optional"`
	// ConcurrentJobs is how many jobs, as a rule each of them a domain, all
	// servers together crawl at once.
	ConcurrentJobs int `hcl:"concurrent_jobs,optional"`
}

// Workers is how many messages one instance of a service handles at once.
type Workers struct {
	Downloader int `hcl:"downloader,optional"`
	Spider     int `hcl:"spider,optional"`
	Pipeline   int `hcl:"pipeline,optional"`
	Exporter   int `hcl:"exporter,optional"`
}

// Operator is when a job is paused for failing.
type Operator struct {
	MaxErrorRate float64 `hcl:"max_error_rate,optional"`
	MinPages     int     `hcl:"min_pages,optional"`
}

// Dirs are the configuration directories, the user's own first.
func Dirs() []string {
	var dirs []string
	// The root user and services use the system's.
	if os.Getuid() != 0 && os.Getenv("STATE_DIRECTORY") == "" {
		if d, err := os.UserConfigDir(); err == nil { // $XDG_CONFIG_HOME or ~/.config
			dirs = append(dirs, filepath.Join(d, "scratchy"))
		}
	}
	return append(dirs, "/etc/scratchy")
}

// environ lets settings use environment variables, as in env.HOSTNAME.
func environ() *hcl.EvalContext {
	vars := map[string]cty.Value{}
	for _, e := range os.Environ() {
		if name, value, _ := strings.Cut(e, "="); hclsyntax.ValidIdentifier(name) {
			vars[name] = cty.StringVal(value)
		}
	}
	return &hcl.EvalContext{Variables: map[string]cty.Value{"env": cty.ObjectVal(vars)}}
}

// Load reads the settings from path. SCRATCHY_TOKEN
// and SCRATCHY_NATS_TOKEN override the file, so secrets can stay out of it.
//
// Without a path it reads scratchy.hcl from the first of Dirs that has one.
// Services, when given, replace those the file names.
func Load(path, userAgent string, services ...string) (*Config, error) {
	c := &Config{}
	if path == "" {
		for _, d := range Dirs() {
			if _, err := os.Stat(filepath.Join(d, "scratchy.hcl")); err == nil {
				path = filepath.Join(d, "scratchy.hcl")
				break
			}
		}
	}
	if path != "" {
		if err := hclsimple.DecodeFile(path, environ(), c); err != nil {
			return nil, err
		}
	}
	if len(services) > 0 {
		c.Services = services
	}
	return c, c.Finish(userAgent)
}

func def[T comparable](v *T, d T) {
	var zero T
	if *v == zero {
		*v = d
	}
}

// Finish fills in defaults and checks the result.
func (c *Config) Finish(userAgent string) error {
	if c.DataDir == "" {
		c.DataDir = defaultDataDir()
	}
	if abs, err := filepath.Abs(c.DataDir); err == nil {
		c.DataDir = abs
	}
	if c.JobsDir == "" {
		c.JobsDir = filepath.Join(Dirs()[0], "jobs.d")
	}
	if c.TypesDir == "" {
		c.TypesDir = filepath.Join(Dirs()[0], "types.d")
	}
	if c.TopicsDir == "" {
		c.TopicsDir = filepath.Join(Dirs()[0], "topics.d")
	}
	def(&c.LogLevel, "info")
	if len(c.Services) == 0 || slices.Contains(c.Services, "all") {
		c.Services = Services
	}
	for _, s := range c.Services {
		if s != c.joined && !slices.Contains(Services, s) {
			return fmt.Errorf("unknown service %q; the services are %s", s, strings.Join(Services, ", "))
		}
	}
	for i, b := range c.Blocks {
		if !slices.Contains(added, b.Type) {
			return fmt.Errorf("service %q: the program has no such service of its own", b.Type)
		}
		if slices.ContainsFunc(c.Blocks[:i], func(o *Backend) bool { return o.Type == b.Type }) {
			return fmt.Errorf("service %q has two blocks", b.Type)
		}
	}
	for _, m := range c.Middleware {
		if !slices.Contains(Stages, m.Stage) {
			return fmt.Errorf("middleware %q %q: there is no stage %q; the stages are %s", m.Stage, m.Name, m.Stage, strings.Join(Stages, ", "))
		}
	}
	if c.API == nil {
		c.API = &API{}
	}
	if c.NATS == nil {
		c.NATS = &NATS{}
	}
	if c.Database == nil {
		c.Database = &Backend{Type: "sqlite"}
	}
	if c.Embedding == nil {
		c.Embedding = &Backend{Type: "builtin"}
	}
	c.NATS.Join = len(c.Own()) == len(c.Services)
	if c.Storage == nil && !c.NATS.Join {
		c.Storage = &Backend{Type: "local"}
	}
	if c.Cache == nil && !c.NATS.Join {
		c.Cache = &Backend{Type: "local"}
	}
	if c.Downloader == nil {
		c.Downloader = &Downloader{}
	}
	if c.Scheduler == nil {
		c.Scheduler = &Scheduler{}
	}
	if c.Workers == nil {
		c.Workers = &Workers{}
	}
	if c.Operator == nil {
		c.Operator = &Operator{}
	}
	for name, v := range map[string]*string{
		"SCRATCHY_TOKEN": &c.API.Token, "SCRATCHY_NATS_TOKEN": &c.NATS.Token,
	} {
		if e := os.Getenv(name); e != "" {
			*v = e
		}
	}
	def(&c.API.Listen, "127.0.0.1:7410")
	def(&c.NATS.Replicas, 1)
	def(&c.Downloader.Type, "http")
	def(&c.Downloader.UserAgent, userAgent)
	def(&c.Downloader.Timeout, "30s")
	def(&c.Downloader.MaxBody, 5<<20)
	def(&c.Scheduler.Queue, "priority")
	def(&c.Scheduler.ConcurrentJobs, 100)
	def(&c.Workers.Downloader, 16)
	def(&c.Workers.Spider, runtime.GOMAXPROCS(0)) // a container may have fewer than NumCPU
	def(&c.Workers.Pipeline, 4)
	def(&c.Workers.Exporter, 64)
	if c.WebDriver == nil {
		c.WebDriver = &WebDriver{}
	}
	def(&c.WebDriver.Pages, 4)
	def(&c.WebDriver.Timeout, "20s")
	if b := c.WebDriver.Browser; b != "" && b != "chrome" && b != "firefox" {
		return fmt.Errorf("webdriver: browser is %q, not chrome or firefox", b)
	}
	if d, err := time.ParseDuration(c.WebDriver.Timeout); err != nil || d <= 0 || d > 30*time.Second {
		return errors.New("webdriver: timeout must be a duration of at most 30s")
	}
	if c.WebDriver.Pages < 0 {
		return errors.New("webdriver: pages must not be negative")
	}
	def(&c.Operator.MaxErrorRate, 0.5)
	def(&c.Operator.MinPages, 20)

	if c.Scheduler.ConcurrentJobs < 0 {
		return errors.New("scheduler: concurrent_jobs must not be negative")
	}
	if d, err := time.ParseDuration(c.Downloader.Timeout); err != nil || d <= 0 || d > time.Minute {
		return errors.New("downloader: timeout must be a duration of at most 1m")
	}
	if slices.Contains(c.Services, "api") && c.API.Token == "" && !Loopback(c.API.Listen) {
		return fmt.Errorf("api: listening on %s needs a token (or SCRATCHY_TOKEN)", c.API.Listen)
	}
	for _, o := range c.API.Origins {
		if u, err := url.Parse(o); err != nil || (u.Scheme != "https" && u.Scheme != "http") || u.Host == "" || o != u.Scheme+"://"+u.Host {
			return fmt.Errorf("api: origin %q should be like https://review.example.com", o)
		}
		if c.API.Token == "" {
			return errors.New("api: origins need a token (or SCRATCHY_TOKEN)")
		}
	}
	n := c.NATS
	if n.Items == nil {
		n.Items = &Items{Unset: true}
	}
	def(&n.Items.Age, "720h")
	def(&n.Items.Size, "4GB")
	if d, err := time.ParseDuration(n.Items.Age); err != nil || d < 0 {
		return errors.New("nats: the age of items must be a duration such as 720h, or 0 for any")
	}
	if _, err := model.ParseSize(n.Items.Size); err != nil {
		return fmt.Errorf("nats: size of items: %s", model.AsError(err).Message)
	}
	if n.URL != "" && (n.Listen != "" || n.Cluster != nil) {
		return errors.New("nats: url uses an external server; remove listen and cluster")
	}
	if n.URL == "" && len(c.Services) < len(Services) && (n.Listen == "" || n.Listen == Off) && n.Cluster == nil {
		return errors.New("nats: running only some services needs a shared server: set url, or listen or cluster")
	}
	switch {
	case n.URL != "":
	case n.Token == "" && c.API.Token != "" && n.Cluster == nil:
		// Without a token NATS would be a way around the API's.
		n.Token = c.API.Token
		def(&n.Listen, "127.0.0.1:7411")
	case n.Token == "" && c.API.Token != "":
		def(&n.Listen, Off) // the members' API tokens may differ
	default:
		def(&n.Listen, "127.0.0.1:7411")
	}
	if n.Listen != "" && n.Listen != Off && n.Token == "" && !Loopback(n.Listen) {
		return fmt.Errorf("nats: listening on %s needs a token (or SCRATCHY_NATS_TOKEN)", n.Listen)
	}
	if n.Cluster != nil {
		if n.Token == "" && !Loopback(n.Cluster.Listen) {
			return errors.New("nats: a cluster needs a token (or SCRATCHY_NATS_TOKEN)")
		}
		if n.ServerName == "" {
			return errors.New("nats: a cluster member needs a server_name that is unique and stays the same")
		}
	}
	return nil
}

// FetchTimeout is Timeout parsed; Finish has checked it.
func (d *Downloader) FetchTimeout() time.Duration { t, _ := time.ParseDuration(d.Timeout); return t }

// Loopback reports whether addr (host:port) is only reachable from this machine.
func Loopback(addr string) bool {
	host, _, err := net.SplitHostPort(addr)
	if err != nil {
		return false
	}
	ip := net.ParseIP(host)
	return host == "localhost" || (ip != nil && ip.IsLoopback())
}

func defaultDataDir() string {
	if d := os.Getenv("STATE_DIRECTORY"); d != "" { // set by systemd
		return d
	}
	if d := os.Getenv("XDG_DATA_HOME"); d != "" {
		return filepath.Join(d, "scratchy")
	}
	if home, err := os.UserHomeDir(); err == nil {
		return filepath.Join(home, ".local", "share", "scratchy")
	}
	return "scratchy-data"
}
