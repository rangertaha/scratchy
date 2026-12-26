package model

import (
	"reflect"
	"strings"

	"github.com/hashicorp/hcl/v2/hclwrite"
	"github.com/zclconf/go-cty/cty"
)

// EncodeSpec writes a spec as a job file, leaving out what is not set.
// DecodeSpec reads the same spec back.
func EncodeSpec(s Spec) []byte {
	f := hclwrite.NewEmptyFile()
	encodeBlock(f.Body(), "job", reflect.ValueOf(s))
	return f.Bytes()
}

func encodeBlock(in *hclwrite.Body, name string, v reflect.Value) {
	var labels []string
	for i := range v.NumField() {
		if _, kind := hclTag(v.Type().Field(i)); kind == "label" {
			labels = append(labels, v.Field(i).String())
		}
	}
	body := in.AppendNewBlock(name, labels).Body()
	for i := range v.NumField() {
		name, kind := hclTag(v.Type().Field(i))
		f := v.Field(i)
		if kind == "label" || name == "" || (kind != "" && f.IsZero()) {
			continue
		}
		if kind != "block" {
			body.SetAttributeValue(name, encodeValue(f))
			continue
		}
		if f.Kind() != reflect.Slice {
			body.AppendNewline()
			encodeBlock(body, name, reflect.Indirect(f))
			continue
		}
		for n := range f.Len() {
			if len(body.Attributes())+len(body.Blocks()) > 0 {
				body.AppendNewline()
			}
			encodeBlock(body, name, f.Index(n))
		}
	}
}

// hclTag splits a field's tag; kind is empty for a required attribute.
func hclTag(f reflect.StructField) (name, kind string) {
	name, kind, _ = strings.Cut(f.Tag.Get("hcl"), ",")
	return name, kind
}

func encodeValue(v reflect.Value) cty.Value {
	switch v = reflect.Indirect(v); v.Kind() {
	case reflect.String:
		return cty.StringVal(v.String())
	case reflect.Bool:
		return cty.BoolVal(v.Bool())
	case reflect.Int:
		return cty.NumberIntVal(v.Int())
	case reflect.Float64:
		return cty.NumberFloatVal(v.Float())
	case reflect.Slice:
		if v.Len() == 0 {
			return cty.EmptyTupleVal
		}
		all := make([]cty.Value, v.Len())
		for i := range all {
			all[i] = encodeValue(v.Index(i))
		}
		return cty.TupleVal(all)
	}
	panic("model: no HCL for " + v.Type().String())
}
