package service

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/rangertaha/scratchy/internal/config"
	"github.com/rangertaha/scratchy/internal/model"
	client "github.com/rangertaha/scratchy/internal/services/webdriver/client"
)

const (
	// settle is the longest wait for a page to stop changing.
	settle = 10 * time.Second
	// calm is how long it must stay the same.
	calm  = 500 * time.Millisecond
	check = 100 * time.Millisecond
)

// kind is a browser with the program that drives it.
type kind struct{ name, driver, binary string }

// find looks for a browser that can be driven.
func find(cfg *config.WebDriver) (kind, error) {
	known := []struct {
		kind
		binaries []string
	}{
		// The driver must have the browser's version, which distributions see to
		// for Chromium.
		{kind{name: "chrome", driver: "chromedriver"}, []string{"chromium", "chromium-browser", "google-chrome", "chrome"}},
		{kind{name: "firefox", driver: "geckodriver"}, []string{"firefox", "firefox-esr"}},
	}
	for _, k := range known {
		if cfg.Browser != "" && cfg.Browser != k.name {
			continue
		}
		if cfg.Driver != "" {
			k.driver = cfg.Driver
		}
		var err error
		if k.driver, err = exec.LookPath(k.driver); err != nil {
			continue
		}
		if cfg.Binary != "" {
			k.binaries = []string{cfg.Binary}
		}
		for _, b := range k.binaries {
			if k.binary, err = exec.LookPath(b); err == nil {
				return k.kind, nil
			}
		}
	}
	return kind{}, errors.New("no browser with its driver: install chromium and chromedriver, or firefox and geckodriver")
}

// browser is a running browser, which opens one page at a time.
type browser struct {
	kind    kind
	cfg     *config.WebDriver
	leash   *leash
	exited  chan struct{} // closed when the driver has ended
	dir     string
	base    string
	session string
	agent   string
	proxy   *proxy
	http    *http.Client
	pages   int
	used    time.Time
}

// open starts a browser with a home of its own in dir.
func open(ctx context.Context, k kind, cfg *config.WebDriver, allowPrivate bool, dir, agent string) (b *browser, err error) {
	b = &browser{kind: k, cfg: cfg, exited: make(chan struct{}), http: &http.Client{Transport: &http.Transport{}}}
	defer func() {
		if err != nil {
			b.close()
		}
	}()
	if b.dir, err = os.MkdirTemp(dir, "b"); err != nil {
		return b, err
	}
	if b.proxy, err = newProxy(allowPrivate); err != nil {
		return b, err
	}
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		return b, err
	}
	port := l.Addr().(*net.TCPAddr).Port
	_ = l.Close()
	args := []string{"--port=" + strconv.Itoa(port)}
	if k.name == "firefox" {
		args = append(args, "--host=127.0.0.1", "--websocket-port=0")
	}
	cmd := exec.Command(k.driver, args...)
	// The server's own environment has tokens in it.
	cmd.Env = []string{"PATH=" + os.Getenv("PATH"), "LANG=C.UTF-8", "HOME=" + b.dir, "TMPDIR=" + b.dir, "XDG_CONFIG_HOME=" + b.dir, "XDG_CACHE_HOME=" + b.dir, "XDG_RUNTIME_DIR=" + b.dir}
	cmd.Dir = b.dir
	if b.leash, err = newLeash(b.dir, cmd.Env); err != nil {
		return b, err
	}
	cmd.SysProcAttr = &syscall.SysProcAttr{Setpgid: true, Pgid: b.leash.cmd.Process.Pid}
	if err = cmd.Start(); err != nil {
		close(b.exited)
		return b, err
	}
	go func() { _ = cmd.Wait(); close(b.exited) }()
	b.base = "http://127.0.0.1:" + strconv.Itoa(port)
	for {
		if err = b.call(ctx, http.MethodGet, "/status", nil, nil); err == nil {
			break
		}
		select {
		case <-ctx.Done():
			return b, ctx.Err()
		case <-b.exited:
			return b, fmt.Errorf("%s has ended", filepath.Base(k.driver))
		case <-time.After(50 * time.Millisecond):
		}
	}
	return b, b.start(ctx, agent)
}

// start begins a session.
func (b *browser) start(ctx context.Context, agent string) error {
	caps := map[string]any{
		"pageLoadStrategy": "eager", "unhandledPromptBehavior": "dismiss",
		"timeouts": map[string]int64{"pageLoad": b.cfg.Wait().Milliseconds(), "script": 5000},
	}
	// Pictures are not looked at, and nothing goes around the proxy.
	if b.kind.name == "chrome" {
		caps["goog:chromeOptions"] = map[string]any{
			"binary": b.kind.binary,
			"args": append([]string{
				"--headless=new", "--proxy-server=http://" + b.proxy.addr(), "--proxy-bypass-list=<-loopback>",
				"--force-webrtc-ip-handling-policy=disable_non_proxied_udp", "--disable-quic",
				"--blink-settings=imagesEnabled=false", "--mute-audio", "--disable-gpu", "--disable-dev-shm-usage", "--window-size=1366,900",
			}, b.cfg.Args...),
			"prefs": map[string]any{"download_restrictions": 3},
		}
	} else {
		host, port, _ := net.SplitHostPort(b.proxy.addr())
		n, _ := strconv.Atoi(port)
		prefs := map[string]any{
			"network.proxy.type": 1, "network.proxy.http": host, "network.proxy.http_port": n, "network.proxy.ssl": host, "network.proxy.ssl_port": n,
			"network.proxy.no_proxies_on": "", "network.proxy.allow_hijacking_localhost": true, "network.proxy.failover_direct": false,
			"media.peerconnection.enabled": false, "network.http.http3.enable": false, "network.dns.disablePrefetch": true,
			"permissions.default.image": 2, "media.autoplay.default": 5, "browser.download.useDownloadDir": false,
		}
		if agent != "" {
			prefs["general.useragent.override"] = agent
		}
		caps["moz:firefoxOptions"] = map[string]any{"binary": b.kind.binary, "args": append([]string{"-headless"}, b.cfg.Args...), "prefs": prefs}
	}
	var out struct {
		SessionID string `json:"sessionId"`
	}
	if err := b.call(ctx, http.MethodPost, "/session", map[string]any{"capabilities": map[string]any{"alwaysMatch": caps}}, &out); err != nil {
		return err
	}
	b.session, b.agent = "/session/"+out.SessionID, agent
	return nil
}

func (b *browser) close() {
	if b.session != "" {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		_ = b.call(ctx, http.MethodDelete, b.session, nil, nil)
		cancel()
	}
	if b.leash != nil {
		b.leash.kill()
		<-b.exited
	}
	if b.proxy != nil {
		b.proxy.close()
	}
	b.http.CloseIdleConnections()
	if b.dir != "" {
		for range 10 { // the browser's processes may still be ending
			if os.RemoveAll(b.dir) == nil {
				break
			}
			time.Sleep(50 * time.Millisecond)
		}
	}
}

// netError is the part of a driver's message that says what went wrong.
var netError = regexp.MustCompile(`net::ERR_\w+|about:neterror\?e=\w+`)

// tooLarge is a page that will not get smaller.
var errTooLarge = model.Invalid("the page is too large once its scripts have run")

// render opens a page and waits until it stops changing.
func (b *browser) render(ctx context.Context, p client.Page, most int64) (out client.Rendered, html []byte, err error) {
	b.pages++
	b.proxy.bytes.Store(0)
	start := time.Now()
	switch {
	case b.kind.name == "chrome":
		// It is sent as Chrome's own when empty, which says that it is headless.
		if p.Agent != "" {
			if err := b.devtools(ctx, "Network.setUserAgentOverride", map[string]any{"userAgent": p.Agent, "acceptLanguage": p.Language}); err != nil {
				return out, nil, err
			}
		}
	case p.Agent != b.agent:
		if err := b.call(ctx, http.MethodDelete, b.session, nil, nil); err != nil {
			return out, nil, err
		}
		b.session = ""
		if err := b.start(ctx, p.Agent); err != nil {
			return out, nil, err
		}
	}
	err = b.call(ctx, http.MethodPost, b.session+"/url", map[string]string{"url": p.URL}, nil)
	if e := new(driverError); errors.As(err, &e) {
		if e.Code != "timeout" { // which leaves what has loaded
			if m := netError.FindString(e.Message); m != "" {
				return out, nil, errors.New(m)
			}
			return out, nil, errors.New(e.Code)
		}
	} else if err != nil {
		return out, nil, err
	}
	if out.Status, err = b.settle(ctx); err != nil {
		return out, nil, err
	}
	// Not /url, which has the address that was asked for when Chrome shows a page
	// of its own because the site did not answer.
	if err := b.call(ctx, http.MethodPost, b.session+"/execute/sync", map[string]any{"script": "return location.href", "args": []any{}}, &out.URL); err != nil {
		return out, nil, err
	}
	if !strings.HasPrefix(out.URL, "http://") && !strings.HasPrefix(out.URL, "https://") {
		return out, nil, errors.New("the page did not load")
	}
	var source string
	if err := b.call(ctx, http.MethodGet, b.session+"/source", nil, &source); err != nil {
		return out, nil, err
	}
	if int64(len(source)) > most {
		return out, nil, errTooLarge
	}
	out.Bytes, out.Millis = b.proxy.bytes.Load(), time.Since(start).Milliseconds()
	return out, []byte(source), nil
}

// look says how much there is on the page, and with what status it came.
const look = `const n = performance.getEntriesByType("navigation")[0];
return [document.readyState === "loading" ? -1 : document.getElementsByTagName("*").length,
  document.body ? document.body.textContent.length : 0,
  performance.getEntriesByType("resource").length, n && n.responseStatus || 0];`

func (b *browser) settle(ctx context.Context) (status int, err error) {
	var last [4]int
	since, end := time.Now(), time.Now().Add(settle)
	for time.Now().Before(end) {
		var now [4]int
		if err := b.call(ctx, http.MethodPost, b.session+"/execute/sync", map[string]any{"script": look, "args": []any{}}, &now); err != nil {
			if !errors.As(err, new(*driverError)) {
				return status, err
			}
			now[0] = -1 // the page is being replaced by another
		}
		if now != last {
			last, since = now, time.Now()
		}
		status = now[3]
		if now[0] >= 0 && time.Since(since) >= calm {
			break
		}
		select {
		case <-ctx.Done():
			return status, ctx.Err()
		case <-time.After(check):
		}
	}
	return status, nil
}

// clean leaves the page and forgets what its site stored.
func (b *browser) clean(ctx context.Context, at string) error {
	if b.kind.name == "firefox" {
		if err := b.call(ctx, http.MethodDelete, b.session+"/cookie", nil, nil); err != nil {
			return err
		}
	}
	if err := b.call(ctx, http.MethodPost, b.session+"/url", map[string]string{"url": "about:blank"}, nil); err != nil {
		return err
	}
	if b.kind.name != "chrome" {
		return nil
	}
	if u, err := url.Parse(at); err == nil && u.Host != "" {
		if err := b.devtools(ctx, "Storage.clearDataForOrigin", map[string]any{"origin": u.Scheme + "://" + u.Host, "storageTypes": "all"}); err != nil {
			return err
		}
	}
	return b.devtools(ctx, "Network.clearBrowserCookies", map[string]any{})
}

func (b *browser) devtools(ctx context.Context, cmd string, params map[string]any) error {
	return b.call(ctx, http.MethodPost, b.session+"/goog/cdp/execute", map[string]any{"cmd": cmd, "params": params}, nil)
}

// driverError is an error that the driver reports.
type driverError struct {
	Code    string `json:"error"`
	Message string `json:"message"`
}

func (e *driverError) Error() string { return e.Code + ": " + e.Message }

// maxAnswer is the most that is read from a driver.
const maxAnswer = 64 << 20

// call sends a WebDriver command: https://www.w3.org/TR/webdriver2/.
func (b *browser) call(ctx context.Context, method, path string, in, out any) error {
	var body io.Reader
	if method == http.MethodPost {
		data, err := json.Marshal(in)
		if err != nil {
			return err
		}
		body = bytes.NewReader(data)
	}
	req, err := http.NewRequestWithContext(ctx, method, b.base+path, body)
	if err != nil {
		return err
	}
	req.Header.Set("Content-Type", "application/json; charset=utf-8")
	res, err := b.http.Do(req)
	if err != nil {
		return err
	}
	defer func() { _ = res.Body.Close() }()
	data, err := io.ReadAll(io.LimitReader(res.Body, maxAnswer+1))
	if err != nil {
		return err
	}
	if len(data) > maxAnswer {
		return errTooLarge
	}
	var v struct {
		Value json.RawMessage `json:"value"`
	}
	if err := json.Unmarshal(data, &v); err != nil {
		return fmt.Errorf("the driver's answer: %w", err)
	}
	if res.StatusCode/100 != 2 {
		e := new(driverError)
		if err := json.Unmarshal(v.Value, e); err != nil {
			return err
		}
		return e
	}
	if out == nil {
		return nil
	}
	return json.Unmarshal(v.Value, out)
}
