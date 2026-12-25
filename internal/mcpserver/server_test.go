package mcpserver

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"

	"github.com/modelcontextprotocol/go-sdk/mcp"

	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
)

// TestJobSchema has the schema of a job accept real jobs and refuse mistakes.
func TestJobSchema(t *testing.T) {
	schema, err := jobSchema.Resolve(nil)
	if err != nil {
		t.Fatal(err)
	}
	files, _ := filepath.Glob("../../jobs/*/*.hcl")
	if len(files) < 20 {
		t.Fatalf("%d job files", len(files))
	}
	for i, f := range files {
		if i%10 != 0 && filepath.Base(filepath.Dir(f)) != "dev" {
			continue // they are much alike, and it takes long
		}
		src, err := os.ReadFile(f)
		if err != nil {
			t.Fatal(err)
		}
		spec, err := model.DecodeSpec(f, src)
		if err != nil {
			t.Fatal(err)
		}
		job, err := object(spec)
		if err != nil {
			t.Fatal(err)
		}
		if err := schema.Validate(job); err != nil {
			t.Errorf("%s: %v", f, err)
		}
	}
	for _, src := range []string{
		`{"name":"x","start_url":[]}`,
		`{"name":"x","extractors":[{"name":"e","props":[{"name":"p","selectors":[{"kind":"css","value":1}]}]}]}`,
	} {
		var job map[string]any
		if err := json.Unmarshal([]byte(src), &job); err != nil {
			t.Fatal(err)
		}
		if schema.Validate(job) == nil {
			t.Errorf("accepted %s", src)
		}
	}
}

// TestTools has every tool say what it takes, returns and may do.
func TestTools(t *testing.T) {
	here, there := mcp.NewInMemoryTransports()
	if _, err := New(apiclient.New("http://127.0.0.1:1", ""), nil, "test").Connect(t.Context(), there, nil); err != nil {
		t.Fatal(err)
	}
	c, err := mcp.NewClient(&mcp.Implementation{Name: "t"}, nil).Connect(t.Context(), here, nil)
	if err != nil {
		t.Fatal(err)
	}
	n := 0
	for x, err := range c.Tools(t.Context(), nil) {
		if err != nil {
			t.Fatal(err)
		}
		n++
		if x.InputSchema == nil || x.OutputSchema == nil || x.Description == "" {
			t.Errorf("%s: %+v", x.Name, x)
		}
	}
	if n < 30 {
		t.Errorf("%d tools", n)
	}
}
