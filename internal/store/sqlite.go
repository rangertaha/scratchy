package store

import (
	"net/url"
	"os"
	"path/filepath"

	"github.com/glebarez/sqlite"
	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/config"
)

func init() { Register("sqlite", openSQLite) }

func openSQLite(block *config.Backend, dataDir string) (gorm.Dialector, int, error) {
	var c struct {
		Path string `hcl:"path,optional"`
	}
	if err := block.Decode(&c); err != nil {
		return nil, 0, err
	}
	if c.Path == "" {
		c.Path = filepath.Join(dataDir, "scratchy.db")
	}
	if err := os.MkdirAll(filepath.Dir(c.Path), 0o750); err != nil {
		return nil, 0, err
	}
	// Writers wait for each other instead of failing.
	opts := url.Values{"_pragma": {"busy_timeout(10000)", "journal_mode(WAL)", "synchronous(NORMAL)"}, "_txlock": {"immediate"}}
	return sqlite.Open(c.Path + "?" + opts.Encode()), 4, nil
}
