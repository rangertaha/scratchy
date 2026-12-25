package files

import (
	"context"
	"errors"
	"net/url"
	"os"

	"gocloud.dev/blob"
	_ "gocloud.dev/blob/azureblob" // azblob://
	"gocloud.dev/blob/gcsblob"
	_ "gocloud.dev/blob/s3blob" // s3://
	"gocloud.dev/gcp"
	"golang.org/x/oauth2/google"

	"github.com/rangertaha/scratchy/internal/config"
)

func init() {
	Register("gcs", openGCS)
	Register("s3", openS3)
	Register("azure", openAzure)
}

var errNoBucket = errors.New("bucket is required")

// openGCS uses the key in credentials_file, or the machine's own Google
// credentials without one.
func openGCS(ctx context.Context, block *config.Backend, _ string) (*blob.Bucket, error) {
	var c struct {
		Bucket      string `hcl:"bucket"`
		Prefix      string `hcl:"prefix,optional"`
		Credentials string `hcl:"credentials_file,optional"`
	}
	if err := block.Decode(&c); err != nil {
		return nil, err
	}
	if c.Bucket == "" {
		return nil, errNoBucket
	}
	const scope = "https://www.googleapis.com/auth/devstorage.read_write"
	var creds *google.Credentials
	var err error
	if c.Credentials != "" {
		key, rerr := os.ReadFile(c.Credentials)
		if rerr != nil {
			return nil, rerr
		}
		creds, err = google.CredentialsFromJSONWithType(ctx, key, google.ServiceAccount, scope)
	} else {
		creds, err = google.FindDefaultCredentials(ctx, scope)
	}
	if err != nil {
		return nil, err
	}
	client, err := gcp.NewHTTPClient(gcp.DefaultTransport(), gcp.CredentialsTokenSource(creds))
	if err != nil {
		return nil, err
	}
	b, err := gcsblob.OpenBucket(ctx, client, c.Bucket, nil)
	if err != nil {
		return nil, err
	}
	return prefixed(b, c.Prefix), nil
}

// openS3 takes its credentials from the environment, as the AWS tools do.
func openS3(ctx context.Context, block *config.Backend, _ string) (*blob.Bucket, error) {
	var c struct {
		Bucket    string `hcl:"bucket"`
		Prefix    string `hcl:"prefix,optional"`
		Region    string `hcl:"region,optional"`
		Endpoint  string `hcl:"endpoint,optional"`
		PathStyle bool   `hcl:"path_style,optional"`
	}
	if err := block.Decode(&c); err != nil {
		return nil, err
	}
	if c.Bucket == "" {
		return nil, errNoBucket
	}
	q := url.Values{}
	if c.Region != "" {
		q.Set("region", c.Region)
	}
	if c.Endpoint != "" {
		q.Set("endpoint", c.Endpoint)
	}
	if c.PathStyle {
		q.Set("use_path_style", "true")
	}
	u := url.URL{Scheme: "s3", Host: c.Bucket, RawQuery: q.Encode()}
	b, err := blob.OpenBucket(ctx, u.String())
	if err != nil {
		return nil, err
	}
	return prefixed(b, c.Prefix), nil
}

// openAzure takes its credentials from the environment, as the Azure tools do.
func openAzure(ctx context.Context, block *config.Backend, _ string) (*blob.Bucket, error) {
	var c struct {
		Account   string `hcl:"account"`
		Container string `hcl:"container"`
		Prefix    string `hcl:"prefix,optional"`
	}
	if err := block.Decode(&c); err != nil {
		return nil, err
	}
	u := url.URL{Scheme: "azblob", Host: c.Container, RawQuery: url.Values{"storage_account": {c.Account}}.Encode()}
	b, err := blob.OpenBucket(ctx, u.String())
	if err != nil {
		return nil, err
	}
	return prefixed(b, c.Prefix), nil
}
