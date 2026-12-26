package model

import (
	_ "embed"
	"encoding/json"
	"path/filepath"
	"reflect"
	"regexp"
	"slices"
	"strings"
	"sync"

	"github.com/hashicorp/hcl/v2/hclsimple"
	"github.com/hashicorp/hcl/v2/hclwrite"

	"github.com/rangertaha/scratchy/internal/weburl"
)

// ItemType is a kind of item, such as an article, whichever site and extractor
// it comes from. Items are told apart and checked by its props.
type ItemType struct {
	Name string `json:"name" hcl:"name,label"`
	// Title is what people see.
	Title       string `json:"title,omitempty" hcl:"title,optional"`
	Description string `json:"description,omitempty" hcl:"description,optional"`
	// Standard is the type of a metadata standard that it goes by, such as
	// schema:Recipe.
	Standard string `json:"standard,omitempty" hcl:"standard,optional"`
	// Declared keeps the type from items whose extractor does not name it.
	Declared bool       `json:"declared,omitempty" hcl:"declared,optional"`
	Props    []TypeProp `json:"props" hcl:"prop,block"`
}

// TypeProp is what items of a type can or must have.
type TypeProp struct {
	Name        string `json:"name" hcl:"name,label"`
	Title       string `json:"title,omitempty" hcl:"title,optional"`
	Type        string `json:"type,omitempty" hcl:"type,optional"`
	Description string `json:"description,omitempty" hcl:"description,optional"`
	// Keys are its names in metadata standards, the best first: those of the
	// type's own standard, where offers.price is the price within the offers, and
	// those of others, such as og:title or html:author.
	Keys     []string `json:"keys,omitempty" hcl:"keys,optional"`
	Required bool     `json:"required,omitempty" hcl:"required,optional"`
	// Unique props tell the items of the type apart, all of them together: a run keeps
	// the first of those that agree on them.
	Unique bool `json:"unique,omitempty" hcl:"unique,optional"`
	// Values are the only ones a text can have, when there are any.
	Values []string `json:"values,omitempty" hcl:"values,optional"`
	// Merge weighs what all selectors give, as Prop.Merge.
	Merge bool `json:"merge,omitempty" hcl:"merge,optional"`
	// Long texts want more than a line to edit.
	Long bool `json:"long,omitempty" hcl:"long,optional"`
}

// SavedType is a type as the database has it.
type SavedType struct {
	ItemType
	Revision int64 `json:"revision"`
	// Items is how many there are of the type.
	Items int64 `json:"items"`
}

//go:embed types.hcl
var typesHCL []byte

// FirstTypes are the types a new database starts with.
var FirstTypes = sync.OnceValues(func() ([]ItemType, error) { return DecodeTypes("types.hcl", typesHCL) })

var (
	typeName = regexp.MustCompile(`^[a-z][a-z0-9_-]{0,63}$`)
	propType = regexp.MustCompile(`^(string|number|bool|date|object|dict|list\((string|number|bool|date|object|dict)\))$`)
)

// DecodeTypes reads a file of type blocks.
func DecodeTypes(name string, src []byte) ([]ItemType, error) {
	if name == "" {
		name = "types"
	}
	if filepath.Ext(name) != ".hcl" {
		name += ".hcl"
	}
	var f struct {
		Types []ItemType `hcl:"type,block"`
	}
	if err := hclsimple.Decode(name, src, nil, &f); err != nil {
		return nil, Invalid("%s", err)
	}
	if len(f.Types) == 0 {
		return nil, Invalid("%s: there are no type blocks", name)
	}
	seen := map[string]bool{}
	for _, t := range f.Types {
		if !typeName.MatchString(t.Name) || seen[t.Name] {
			return nil, Invalid("type %q: use lower-case letters, digits, - and _, and each name once", t.Name)
		}
		seen[t.Name] = true
		if !slices.ContainsFunc(t.Props, func(p TypeProp) bool { return p.Required }) {
			return nil, Invalid("type %q: at least one prop has to be required, to tell its items from others", t.Name)
		}
		props := map[string]bool{}
		for _, p := range t.Props {
			if p.Name == "" || props[p.Name] {
				return nil, Invalid("type %q: prop %q is there twice", t.Name, p.Name)
			}
			props[p.Name] = true
			if p.Type != "" && !propType.MatchString(p.Type) {
				return nil, Invalid("type %q: prop %q: there is no type %q", t.Name, p.Name, p.Type)
			}
			if len(p.Values) > 0 && p.Type != "" && p.Type != "string" && p.Type != "list(string)" {
				return nil, Invalid("type %q: prop %q: only texts can have values to choose from", t.Name, p.Name)
			}
		}
	}
	return f.Types, nil
}

// EncodeType writes a type as HCL.
func EncodeType(t ItemType) []byte {
	f := hclwrite.NewEmptyFile()
	encodeBlock(f.Body(), "type", reflect.ValueOf(t))
	return f.Bytes()
}

// Text is what a type is about, in words.
func (t ItemType) Text() string {
	words := []string{t.Name, t.Description}
	for _, p := range t.Props {
		words = append(words, strings.ReplaceAll(p.Name, "_", " "), p.Description)
	}
	return strings.Join(slices.DeleteFunc(words, func(w string) bool { return w == "" }), "\n")
}

// Schema is the type as a JSON Schema, which programs can make a form of. The
// props are in order in x-order, as a JSON object has none.
func (t ItemType) Schema() map[string]any {
	props := map[string]any{}
	required := []string{}
	for i, p := range t.Props {
		kind, list := strings.CutPrefix(p.Type, "list(")
		x := map[string]any{}
		switch strings.TrimSuffix(kind, ")") {
		case "number":
			x["type"] = "number"
		case "bool":
			x["type"] = "boolean"
		case "date":
			x["type"], x["format"] = "string", "date-time"
		case "object", "dict":
			x["type"] = "object"
		default:
			x["type"] = "string"
			if p.Required && !list {
				x["minLength"] = 1
			}
			if len(p.Values) > 0 {
				x["enum"] = p.Values
			}
			if p.Long {
				x["x-long"] = true
			}
		}
		if list {
			x = map[string]any{"type": "array", "items": x}
		}
		x["title"], x["x-order"] = titled(p.Title, p.Name), i
		if p.Description != "" {
			x["description"] = p.Description
		}
		props[p.Name] = x
		if p.Required {
			required = append(required, p.Name)
		}
	}
	return map[string]any{
		"$schema": "https://json-schema.org/draft/2020-12/schema", "title": titled(t.Title, t.Name), "description": t.Description,
		"type": "object", "properties": props, "required": required, "additionalProperties": true,
	}
}

// Key is the same for items that agree on the unique props. It is empty when the type has
// none, or the item lacks one.
func (t ItemType) Key(data map[string]any) string {
	parts := []any{t.Name}
	for _, p := range t.Props {
		if !p.Unique {
			continue
		}
		v, ok := data[p.Name]
		if !ok || v == nil || v == "" {
			return ""
		}
		parts = append(parts, v)
	}
	key, err := json.Marshal(parts)
	if err != nil || len(parts) == 1 {
		return ""
	}
	return weburl.Fingerprint(string(key))
}

func titled(title, name string) string {
	if title != "" {
		return title
	}
	name = strings.NewReplacer("_", " ", "-", " ").Replace(name)
	return strings.ToUpper(name[:1]) + name[1:]
}
