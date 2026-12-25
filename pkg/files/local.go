package files

import (
	"context"
	"os"
	"path/filepath"

	"gocloud.dev/blob"
	"gocloud.dev/blob/fileblob"

	"github.com/rangertaha/scratchy/pkg/config"
)

func init() { Register("local", openLocal) }

func openLocal(_ context.Context, block *config.Backend, dataDir string) (*blob.Bucket, error) {
	var c struct {
		Path string `hcl:"path,optional"`
	}
	if err := block.Decode(&c); err != nil {
		return nil, err
	}
	if c.Path == "" {
		c.Path = filepath.Join(dataDir, "files")
	}
	if err := os.MkdirAll(c.Path, 0o750); err != nil {
		return nil, err
	}
	// NoTempDir writes beside the target, so the rename never crosses disks.
	return fileblob.OpenBucket(c.Path, &fileblob.Options{NoTempDir: true, Metadata: fileblob.MetadataDontWrite, DirFileMode: 0o750})
}
