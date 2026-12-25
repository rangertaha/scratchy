package mcpserver

import (
	"encoding/json"
	"reflect"

	"github.com/google/jsonschema-go/jsonschema"

	"github.com/rangertaha/scratchy/internal/model"
)

// These have the fields of the types that hold themselves, for which no schema
// can be inferred directly.
type (
	selectorFields model.Selector
	propFields     model.Prop
	recordsFields  model.Records
)

// jobSchema describes a job as JSON. The types that hold themselves are in $defs.
var jobSchema = func() *jsonschema.Schema {
	o := &jsonschema.ForOptions{TypeSchemas: map[reflect.Type]*jsonschema.Schema{
		reflect.TypeFor[model.Selector](): {Ref: "#/$defs/selector"},
		reflect.TypeFor[model.Prop]():     {Ref: "#/$defs/prop"},
		reflect.TypeFor[model.Records]():  {Ref: "#/$defs/records"},
	}}
	s := schemaOf[model.Spec](o)
	prop := schemaOf[propFields](o)
	// It is left out rather than null, but a spec read from HCL has the null.
	prop.Properties["records"] = &jsonschema.Schema{AnyOf: []*jsonschema.Schema{{Type: "null"}, {Ref: "#/$defs/records"}}}
	s.Defs = map[string]*jsonschema.Schema{
		"selector": schemaOf[selectorFields](o),
		"prop":     prop,
		"records":  schemaOf[recordsFields](o),
	}
	return s
}()

func schemaOf[T any](o *jsonschema.ForOptions) *jsonschema.Schema {
	s, err := jsonschema.For[T](o)
	if err != nil {
		panic(err) // the types are fixed, so a test finds this
	}
	return s
}

// input is the schema of a tool's input in which some properties are limited to
// a few values.
func input[T any](values map[string][]any) *jsonschema.Schema {
	s := schemaOf[T](nil)
	for name, l := range values {
		s.Properties[name].Enum = l
	}
	return s
}

// source is the text of a job that was given as HCL or as an object.
func source(spec string, job map[string]any) (string, error) {
	switch {
	case (spec == "") == (job == nil):
		return "", model.Invalid("give the job either as spec, in HCL, or as job, an object")
	case job == nil:
		return spec, nil
	}
	b, err := json.Marshal(job)
	return string(b), err
}

// object is a value as the object that its JSON is.
func object(v any) (m map[string]any, err error) {
	b, err := json.Marshal(v)
	if err != nil {
		return nil, err
	}
	return m, json.Unmarshal(b, &m)
}
