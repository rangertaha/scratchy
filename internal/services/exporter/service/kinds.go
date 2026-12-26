package service

import (
	"cmp"
	"context"
	"strings"
	"sync"
	"time"

	"github.com/rangertaha/scratchy/internal/extract"
	"github.com/rangertaha/scratchy/internal/model"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

// fresh is how long the item types are good for before they are read again.
const fresh = 10 * time.Second

// kinds are the item types there are.
type kinds struct {
	db *storeclient.Client

	mu   sync.Mutex
	list []model.ItemType
	read time.Time
}

func (k *kinds) all(ctx context.Context) ([]model.ItemType, error) {
	k.mu.Lock()
	defer k.mu.Unlock()
	if time.Since(k.read) < fresh {
		return k.list, nil
	}
	l, err := k.db.Types(ctx)
	if err != nil {
		if k.list != nil {
			k.read = time.Now() // the ones from before do until the store is back
			return k.list, nil
		}
		return nil, err
	}
	list := make([]model.ItemType, len(l))
	for i, t := range l {
		list[i] = t.ItemType
	}
	k.list, k.read = list, time.Now()
	return list, nil
}

// sort gives an item its type, and says what it lacks for that. The key is what the run
// stores only one of: by the type, if the extractor names it and does not say itself what
// is unique, or else the id that the pipeline gave.
func (k *kinds) sort(ctx context.Context, spec *model.Spec, r *model.Record) (key string, err error) {
	list, err := k.all(ctx)
	if err != nil {
		return "", err
	}
	var from model.Extractor
	for _, e := range spec.Extractors {
		if e.Name == r.Item {
			from = e
		}
	}
	key, r.Type, r.Problems = r.ID, "", ""
	if t, ok := extract.Classify(list, from.ItemType, r.Item, r.Data); ok {
		r.Type, r.Problems = t.Name, strings.Join(extract.Problems(t, r.Data), "; ")
		if len(from.Unique) == 0 && t.Name == cmp.Or(from.ItemType, from.Name) {
			key = cmp.Or(t.Key(r.Data), key)
		}
	}
	return key, nil
}
