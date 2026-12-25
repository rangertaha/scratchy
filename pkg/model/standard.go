package model

// Standard is a way in which pages say what is on them, such as schema.org.
type Standard struct {
	Name  string `json:"name"`
	Title string `json:"title"`
	URL   string `json:"url"`
	// How is where a page has it: data (JSON-LD and microdata), meta (tags in
	// the head) or class (names of classes).
	How   string `json:"how"`
	Types int64  `json:"types"`
	Props int64  `json:"props"`
}

// How a page has the data of a standard.
const (
	StandardData  = "data"
	StandardMeta  = "meta"
	StandardClass = "class"
)

// StandardType is a kind of thing that a standard knows.
type StandardType struct {
	Standard    string `json:"standard"`
	Name        string `json:"name"`
	Description string `json:"description,omitempty"`
	// Parents are the types whose properties it has too.
	Parents []string       `json:"parents,omitempty"`
	Props   []StandardProp `json:"props,omitempty"`
}

// StandardProp is a property of a type.
type StandardProp struct {
	Name        string `json:"name"`
	Description string `json:"description,omitempty"`
	// Values are the kinds of value it has: text, url, image, number, bool or
	// date, or types of the standard.
	Values []string `json:"values,omitempty"`
	Many   bool     `json:"many,omitempty"`
	// From is the type it comes from.
	From string `json:"from,omitempty"`
}
