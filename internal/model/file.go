package model

import "time"

// File is a file that a page's item pointed to. Two that hold the same bytes
// are one.
type File struct {
	// ID is the SHA-256 of what the file holds.
	ID          string    `json:"id"`
	ContentType string    `json:"content_type,omitempty"`
	Size        int64     `json:"size"`
	Created     time.Time `json:"created,omitzero"`
	// Width and Height are of an image that could be read.
	Width     int  `json:"width,omitempty"`
	Height    int  `json:"height,omitempty"`
	Thumbnail bool `json:"thumbnail,omitempty"`
}

// Attached is a file of an item, or why there is none.
type Attached struct {
	Item  string `json:"-"`
	Job   string `json:"-"`
	Prop  string `json:"prop"`
	URL   string `json:"url"`
	Error string `json:"error,omitempty"`
	File  *File  `json:"file,omitempty"`
}

// FileName is where a file is in the file store.
func FileName(id string) string { return "media/" + id[:2] + "/" + id }

// ThumbnailName is where the small version of an image is, always a JPEG.
func ThumbnailName(id string) string { return FileName(id) + ".thumb.jpg" }

// FileID reports whether s is the id of a file.
func FileID(s string) bool {
	if len(s) != 64 {
		return false
	}
	for _, c := range s {
		if (c < '0' || c > '9') && (c < 'a' || c > 'f') {
			return false
		}
	}
	return true
}
