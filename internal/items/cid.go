package items

import (
	"encoding/json"
	"fmt"
	"math"

	"github.com/ipfs/go-cid"
	"github.com/ipld/go-ipld-prime/codec/dagcbor"
	"github.com/ipld/go-ipld-prime/datamodel"
	"github.com/ipld/go-ipld-prime/node/basicnode"
	"github.com/multiformats/go-multihash"

	"github.com/rangertaha/scratchy/internal/model"
)

// Block is what an item says, as the DAG-CBOR of {"data": ..., "url": ...}. Its hash is
// the item's id. When it was read, and by which run, is not part of it: a page that
// says the same again gives the same id.
func Block(r model.Record) ([]byte, error) {
	// Numbers and lists have many types in Go, and few in JSON.
	raw, err := json.Marshal(r.Data)
	if err != nil {
		return nil, err
	}
	var data map[string]any
	if err := json.Unmarshal(raw, &data); err != nil {
		return nil, err
	}
	b := basicnode.Prototype.Any.NewBuilder()
	if err := fill(b, map[string]any{"data": data, "url": r.URL}); err != nil {
		return nil, err
	}
	var out writer
	err = dagcbor.Encode(b.Build(), &out)
	return out, err
}

// ID is the CID of an item's block.
func ID(r model.Record) (string, error) {
	block, err := Block(r)
	if err != nil {
		return "", err
	}
	c, err := cid.V1Builder{Codec: cid.DagCBOR, MhType: multihash.SHA2_256}.Sum(block)
	return c.String(), err
}

type writer []byte

func (w *writer) Write(p []byte) (int, error) {
	*w = append(*w, p...)
	return len(p), nil
}

// fill gives a node the value that JSON had.
func fill(n datamodel.NodeAssembler, v any) error {
	switch v := v.(type) {
	case nil:
		return n.AssignNull()
	case bool:
		return n.AssignBool(v)
	case string:
		return n.AssignString(v)
	case float64:
		if v == math.Trunc(v) && math.Abs(v) < 1<<53 {
			return n.AssignInt(int64(v))
		}
		return n.AssignFloat(v)
	case []any:
		l, err := n.BeginList(int64(len(v)))
		if err != nil {
			return err
		}
		for _, x := range v {
			if err := fill(l.AssembleValue(), x); err != nil {
				return err
			}
		}
		return l.Finish()
	case map[string]any: // the encoder sorts the keys
		m, err := n.BeginMap(int64(len(v)))
		if err != nil {
			return err
		}
		for k, x := range v {
			e, err := m.AssembleEntry(k)
			if err != nil {
				return err
			}
			if err := fill(e, x); err != nil {
				return err
			}
		}
		return m.Finish()
	}
	return fmt.Errorf("a %T is not a value of JSON", v)
}
