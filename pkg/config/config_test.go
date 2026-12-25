package config

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func load(t *testing.T, src string) (*Config, error) {
	p := filepath.Join(t.TempDir(), "c.hcl")
	if err := os.WriteFile(p, []byte(src), 0o600); err != nil {
		t.Fatal(err)
	}
	return Load(p, "ua/1")
}

func TestShippedSettings(t *testing.T) {
	c, err := Load("../../packaging/scratchy.hcl", "ua/1")
	if err != nil {
		t.Fatal(err)
	}
	if c.Database.Type != "sqlite" || c.Storage.Type != "local" || len(c.Services) != len(Services) || c.Downloader.UserAgent != "ua/1" {
		t.Errorf("%+v", c)
	}
}

func TestRefused(t *testing.T) {
	for src, want := range map[string]string{
		"api {\nlisten = \"0.0.0.0:80\"\n}":                                            "token",
		`services = ["api", "spin"]`:                                                   "unknown service",
		`services = ["downloader"]`:                                                    "shared server",
		"nats {\nurl = \"nats://x\"\nlisten = \"127.0.0.1:1\"\n}":                      "remove listen",
		"nats {\nlisten = \"0.0.0.0:1\"\n}":                                            "token",
		"downloader {\ntimeout = \"1h\"\n}":                                            "timeout",
		"nats {\ncluster {\nname = \"a\"\nlisten = \"127.0.0.1:1\"\nroutes = []\n}\n}": "server_name",
		`shiny = true`: "shiny",
	} {
		if _, err := load(t, src); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: %v, want it to mention %q", src, err, want)
		}
	}
}

func TestNATSDefaults(t *testing.T) {
	const cluster = "nats {\nserver_name = \"a\"\ncluster {\nname = \"a\"\nlisten = \"127.0.0.1:1\"\nroutes = []\n}\n}\n"
	for src, want := range map[string][2]string{
		"":                        {"127.0.0.1:7411", ""},
		"api {\ntoken = \"t\"\n}": {"127.0.0.1:7411", "t"},
		"api {\ntoken = \"t\"\n}\nnats {\ntoken = \"n\"\n}":      {"127.0.0.1:7411", "n"},
		"nats {\nlisten = \"off\"\n}":                            {Off, ""},
		"nats {\nurl = \"nats://x\"\n}\napi {\ntoken = \"t\"\n}": {"", ""},
		cluster + "api {\ntoken = \"t\"\n}":                      {Off, ""},
	} {
		c, err := load(t, src)
		if err != nil {
			t.Errorf("%s: %v", src, err)
		} else if c.NATS.Listen != want[0] || c.NATS.Token != want[1] {
			t.Errorf("%s: listen %q, token %q", src, c.NATS.Listen, c.NATS.Token)
		}
	}
}

func TestServicesArgument(t *testing.T) {
	p := filepath.Join(t.TempDir(), "c.hcl")
	if err := os.WriteFile(p, nil, 0o600); err != nil {
		t.Fatal(err)
	}
	if _, err := Load(p, "ua/1", "downloader"); err == nil || !strings.Contains(err.Error(), "shared server") {
		t.Errorf("one service on a NATS server of its own: %v", err)
	}
}
