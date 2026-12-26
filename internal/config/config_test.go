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
	c, err := Load("../../configs/scratchy.hcl", "ua/1")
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

func TestEnvironment(t *testing.T) {
	t.Setenv("SCRATCHY_TEST_NAME", "node-1")
	c, err := load(t, "nats {\nserver_name = env.SCRATCHY_TEST_NAME\n}\ndatabase \"sqlite\" {\npath = \"/data/${env.SCRATCHY_TEST_NAME}.db\"\n}")
	if err != nil {
		t.Fatal(err)
	}
	var db struct {
		Path string `hcl:"path"`
	}
	if err := c.Database.Decode(&db); err != nil || db.Path != "/data/node-1.db" || c.NATS.ServerName != "node-1" {
		t.Errorf("name %q, path %q, %v", c.NATS.ServerName, db.Path, err)
	}
	if _, err := load(t, "data_dir = env.SCRATCHY_TEST_UNSET"); err == nil || !strings.Contains(err.Error(), "SCRATCHY_TEST_UNSET") {
		t.Errorf("a variable that is not set: %v", err)
	}
}

func TestContainerSettings(t *testing.T) {
	const file = "../../configs/container.hcl"
	if _, err := Load(file, "ua/1"); err == nil || !strings.Contains(err.Error(), "SCRATCHY_TOKEN") {
		t.Errorf("without a token: %v", err)
	}
	t.Setenv("SCRATCHY_TOKEN", "t")
	if c, err := Load(file, "ua/1"); err != nil || c.API.Listen != "0.0.0.0:7410" || c.NATS.Listen != "127.0.0.1:7411" {
		t.Errorf("%+v, %v", c, err)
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
