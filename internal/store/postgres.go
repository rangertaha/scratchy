package store

import (
	"net"
	"net/url"
	"os"
	"strconv"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"

	"github.com/rangertaha/scratchy/internal/config"
)

func init() { Register("postgres", openPostgres) }

func openPostgres(block *config.Backend, _ string) (gorm.Dialector, int, error) {
	c := struct {
		Host     string `hcl:"host,optional"`
		Port     int    `hcl:"port,optional"`
		Name     string `hcl:"name"`
		User     string `hcl:"user,optional"`
		Password string `hcl:"password,optional"`
		SSLMode  string `hcl:"sslmode,optional"`
		MaxConns int    `hcl:"max_conns,optional"`
	}{}
	if err := block.Decode(&c); err != nil {
		return nil, 0, err
	}
	if c.Host == "" {
		c.Host = "localhost"
	}
	if c.Port == 0 {
		c.Port = 5432
	}
	if c.MaxConns == 0 {
		c.MaxConns = 10
	}
	if p := os.Getenv("SCRATCHY_DB_PASSWORD"); p != "" {
		c.Password = p
	}
	u := url.URL{Scheme: "postgres", Path: "/" + c.Name, Host: net.JoinHostPort(c.Host, strconv.Itoa(c.Port))}
	q := url.Values{}
	if c.Host[0] == '/' { // the directory of a Unix socket
		u.Host = ""
		q.Set("host", c.Host)
		q.Set("port", strconv.Itoa(c.Port))
	}
	switch {
	case c.User != "" && c.Password != "":
		u.User = url.UserPassword(c.User, c.Password)
	case c.User != "":
		u.User = url.User(c.User)
	}
	if c.SSLMode != "" {
		q.Set("sslmode", c.SSLMode)
	}
	u.RawQuery = q.Encode()
	return postgres.Open(u.String()), c.MaxConns, nil
}
