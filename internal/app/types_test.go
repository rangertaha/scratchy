package app

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"slices"
	"strings"
	"testing"

	"github.com/modelcontextprotocol/go-sdk/mcp"

	"github.com/rangertaha/scratchy/internal/model"
	apiclient "github.com/rangertaha/scratchy/internal/services/api/client"
)

// TestTypedJob takes a job from a type's draft to items that are searched and
// corrected.
func TestTypedJob(t *testing.T) {
	t.Parallel()
	names := []string{"Copper", "Wheat", "Silver"}
	site := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/html")
		if r.URL.Path == "/" {
			for i := range names {
				fmt.Fprintf(w, `<a href="/a/%d">x</a>`, i)
			}
			return
		}
		var i int
		if _, err := fmt.Sscanf(r.URL.Path, "/a/%d", &i); err != nil || i >= len(names) {
			http.NotFound(w, r)
			return
		}
		fmt.Fprintf(w, `<script type="application/ld+json">{"symbol":"S%d"}</script><h1 itemprop="name">%s</h1><b class="price">%d.5</b><p class="description">The market for %[2]s today</p>`, i, names[i], i)
	}))
	t.Cleanup(site.Close)
	const origin = "https://review.example"
	cfg := settings(t)
	cfg.API.Token, cfg.API.Origins = "t0ken", []string{origin}
	d := start(t, cfg)
	d.healthy(t)
	ctx := t.Context()

	sess, err := mcp.NewClient(&mcp.Implementation{Name: "agent", Version: "1"}, nil).Connect(ctx,
		&mcp.StreamableClientTransport{Endpoint: d.url + "/mcp", HTTPClient: &http.Client{Transport: bearer("t0ken")}}, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = sess.Close() }()
	r, err := sess.CallTool(ctx, &mcp.CallToolParams{Name: "draft_job", Arguments: map[string]any{"types": []string{"asset"}, "urls": []string{site.URL + "/"}, "name": "typed"}})
	if err != nil || r.IsError {
		t.Fatalf("draft_job: %+v, %v", r, err)
	}
	src, _ := r.StructuredContent.(map[string]any)["source"].(string)
	drafted, _ := r.StructuredContent.(map[string]any)["job"].(map[string]any)
	r, err = sess.CallTool(ctx, &mcp.CallToolParams{Name: "try_job", Arguments: map[string]any{"job": drafted, "url": site.URL + "/a/1"}})
	if err != nil || r.IsError || len(r.StructuredContent.(map[string]any)["records"].([]any)) != 1 {
		t.Errorf("try_job with an object: %+v, %v", r, err)
	}
	if r, err := sess.CallTool(ctx, &mcp.CallToolParams{Name: "try_job", Arguments: map[string]any{}}); err != nil || !r.IsError {
		t.Errorf("try_job without a job: %+v, %v", r, err)
	}
	src = strings.Replace(src, `"1s"`, `"10ms"`, 1)
	if !strings.Contains(src, "symbol (string, required)") {
		t.Fatalf("draft:\n%s", src)
	}

	with := func(prop, css string) string {
		return strings.Replace(src, `extends   = "asset"`, "extends = \"asset\"\nselector {\nprop = \""+prop+"\"\nkind = \"css\"\nvalue = \""+css+"\"\n}", 1)
	}
	wrong := with("land", ".land")
	if _, err := d.Save(ctx, "j.hcl", wrong); wrong == src || err == nil || !strings.Contains(err.Error(), `no property "land"`) {
		t.Errorf("a property that is not there: %v", err)
	}
	d.until(t, d.submit(t, src), model.Completed)
	// The job works. One whose selector is broken does not, and says so.
	check := func(run bool) (k model.Check) {
		t.Helper()
		r, err := sess.CallTool(ctx, &mcp.CallToolParams{Name: "check_job", Arguments: map[string]any{"name": "typed", "run": run}})
		if err != nil || r.IsError {
			t.Fatalf("check_job: %+v, %v", r, err)
		}
		b, _ := json.Marshal(r.StructuredContent)
		if err := json.Unmarshal(b, &k); err != nil {
			t.Fatal(err)
		}
		return k
	}
	if k := check(false); !k.OK || !k.Final || k.Items != 3 || len(k.Sample) != 3 {
		t.Errorf("check of a job that works: %+v", k)
	}
	broken := strings.Replace(src, `extends   = "asset"`, "prop \"symbol\" {\nselector {\nkind = \"css\"\nvalue = \"h1\"\n}\n}\nprop \"name\" {\nselector {\nkind = \"css\"\nvalue = \".nome\"\n}\n}", 1)
	if _, err := d.Save(ctx, "j.hcl", broken); err != nil || broken == src {
		t.Fatal(err)
	}
	if k := check(true); k.OK || !k.Final || len(k.Findings) == 0 || k.Findings[0].Severity != model.Broken || k.Findings[0].Prop != "name" || k.Findings[0].Fix == "" {
		t.Errorf("check of a broken job: %+v", k)
	}
	if _, err := d.Save(ctx, "j.hcl", src); err != nil {
		t.Fatal(err)
	}
	if k := check(true); !k.OK || k.Items != 3 {
		t.Errorf("check of the fixed job: %+v", k)
	}
	if err := d.DeleteType(ctx, "asset"); err == nil || !strings.Contains(err.Error(), "typed") {
		t.Errorf("a type in use: %v", err)
	}

	var hits []model.Hit
	eventually(t, "the items to be found", func() bool {
		hits, err = d.ToReview(ctx, url.Values{"type": {"asset"}, "domain": {"127.0.0.1"}, "odd": {"true"}})
		return err == nil && len(hits) == 3 && hits[0].Type == "asset"
	})
	first := hits[slices.IndexFunc(hits, func(h model.Hit) bool { return h.Data["name"] == "Silver" })]
	same := 0
	for _, h := range hits {
		if h.ID == first.ID {
			same++
		}
	}
	if same != 1 || !strings.HasPrefix(first.ID, "bafyrei") {
		t.Errorf("the id %q is of %d items", first.ID, same)
	}
	if first.Data["name"] != "Silver" || first.Data["price"] != 2.5 || first.Problems != "" {
		t.Errorf("found %+v", first)
	}
	agent := apiclient.New(d.url, "t0ken")
	agent.By = model.ByAgent
	// What is wrong with an item is put right in the job, and the item stays.
	right := map[string]any{"name": "The market for Silver today"}
	was, err := d.SavedJob(ctx, "typed")
	if err != nil {
		t.Fatal(err)
	}
	got, err := agent.Review(ctx, model.Review{Job: "typed", URL: first.URL, Values: right})
	if err != nil || len(got.Changes) != 1 || got.Revision != was.Revision+1 {
		t.Fatalf("an agent's correction: %+v, %v", got, err)
	}
	if i, err := d.Item(ctx, first.ID); err != nil || i.Data["name"] != "Silver" || len(i.Corrections) == 0 || i.Corrections[0].Prop != "name" || i.Corrections[0].By != model.ByAgent {
		t.Errorf("the item after it: %+v, %v", i, err)
	}
	now, err := d.SavedJob(ctx, "typed")
	if err != nil || now.Revision != was.Revision+1 || now.Corrections[0].By != model.ByAgent {
		t.Errorf("the job is at %d after %d, %v", now.Revision, was.Revision, err)
	}
	for _, bad := range []map[string]any{{"price": "much"}, {"country": "Peru"}, {}} {
		if _, err := d.Review(ctx, model.Review{Job: "typed", URL: first.URL, Item: "asset", Values: bad}); model.AsError(err).Kind != model.KindInvalid {
			t.Errorf("%v: %v", bad, err)
		}
	}
	if _, err := d.Review(ctx, model.Review{Job: "typed", URL: site.URL + "/other", Values: right}); model.AsError(err).Kind != model.KindConflict {
		t.Errorf("a page that is not in the cache: %v", err)
	}
	again, err := d.Run(ctx, "typed")
	if err != nil {
		t.Fatal(err)
	}
	d.until(t, again.ID, model.Completed)
	eventually(t, "the next run to have the right names", func() bool {
		l, err := d.Items(ctx, again.ID, "asset", 0, 10)
		return err == nil && len(l) == 3 && !slices.ContainsFunc(l, func(r model.Record) bool { return !strings.HasPrefix(fmt.Sprint(r.Data["name"]), "The market for ") })
	})
	if e, err := d.Evidence(ctx, "typed"); err != nil || len(e.Corrections) == 0 {
		t.Errorf("evidence %+v, %v", e.Corrections, err)
	}

	// What an agent reads and is asked.
	if in := sess.InitializeResult().Instructions; !strings.Contains(in, "scratchy://guide/jobs") {
		t.Errorf("instructions %q", in)
	}
	for uri, want := range map[string]string{
		"scratchy://guide/jobs": "# Job files", "scratchy://schema/job": "$defs", "scratchy://extractors": `extractor "article"`, "scratchy://types": `"asset"`,
		"scratchy://types/asset/schema": "Asset", "scratchy://jobs/typed": `item_type = "asset"`, "scratchy://sites/127.0.0.1": "typed",
	} {
		r, err := sess.ReadResource(ctx, &mcp.ReadResourceParams{URI: uri})
		if err != nil || !strings.Contains(r.Contents[0].Text, want) {
			t.Errorf("%s: %+v, %v", uri, r, err)
		}
	}
	if _, err := sess.ReadResource(ctx, &mcp.ReadResourceParams{URI: "scratchy://jobs/none"}); err == nil {
		t.Error("a job that is not there")
	}
	runs, err := d.Jobs(ctx, "", 1)
	if err != nil {
		t.Fatal(err)
	}
	for name, args := range map[string]map[string]string{
		"create_job": {"url": site.URL}, "improve_job": {"name": "typed"}, "fix_job": {"name": "typed"}, "review_items": {"type": "asset"},
		"diagnose_run": {"run": runs[0].ID}, "tune_performance": nil, "define_item_type": {"about": "events"},
	} {
		if p, err := sess.GetPrompt(ctx, &mcp.GetPromptParams{Name: name, Arguments: args}); err != nil || len(p.Messages) == 0 {
			t.Errorf("prompt %s: %+v, %v", name, p, err)
		}
	}
	if _, err := sess.GetPrompt(ctx, &mcp.GetPromptParams{Name: "improve_job"}); err == nil {
		t.Error("a prompt without what it needs")
	}
	for _, x := range []struct{ prompt, arg, typed, want string }{{"create_job", "types", "article,prof", "article,profile"}, {"improve_job", "name", "ty", "typed"}} {
		c, err := sess.Complete(ctx, &mcp.CompleteParams{Ref: &mcp.CompleteReference{Type: "ref/prompt", Name: x.prompt}, Argument: mcp.CompleteParamsArgument{Name: x.arg, Value: x.typed}})
		if err != nil || len(c.Completion.Values) != 1 || c.Completion.Values[0] != x.want {
			t.Errorf("%s completed to %+v, %v", x.typed, c, err)
		}
	}

	schema, err := d.Schema(ctx, "asset")
	if err != nil || schema["title"] != "Asset" || len(schema["required"].([]any)) != 2 {
		t.Errorf("schema %v, %v", schema, err)
	}
	ask := func(method, from string) *http.Response {
		req, _ := http.NewRequestWithContext(ctx, method, d.url+"/v1/review", strings.NewReader(fmt.Sprintf(`{"job":"typed","url":%q,"values":{"name":"The market for Silver today"}}`, first.URL)))
		req.Header.Set("Origin", from)
		req.Header.Set("Sec-Fetch-Site", "cross-site")
		if method == http.MethodOptions {
			req.Header.Set("Access-Control-Request-Method", "POST")
		} else {
			req.Header.Set("Authorization", "Bearer t0ken")
		}
		resp, err := http.DefaultClient.Do(req)
		if err != nil {
			t.Fatal(err)
		}
		_ = resp.Body.Close()
		return resp
	}
	if r := ask(http.MethodOptions, origin); r.StatusCode != http.StatusNoContent || r.Header.Get("Access-Control-Allow-Origin") != origin {
		t.Errorf("preflight: %s %v", r.Status, r.Header)
	}
	if r := ask(http.MethodPost, origin); r.StatusCode != http.StatusOK {
		t.Errorf("from the review app: %s", r.Status)
	}
	if r := ask(http.MethodPost, "https://other.example"); r.StatusCode != http.StatusForbidden || r.Header.Get("Access-Control-Allow-Origin") != "" {
		t.Errorf("from elsewhere: %s", r.Status)
	}
}
