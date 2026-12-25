package service

import (
	"io"
	"net/http"

	"github.com/rangertaha/scratchy/internal/model"
)

// content sends a file, or its thumbnail. The file comes from a web site, so a
// browser must neither show it as a page of this server nor guess its type.
func (a *api) content(w http.ResponseWriter, r *http.Request) {
	id := r.PathValue("id")
	if !model.FileID(id) {
		a.fail(w, model.Errorf(model.KindNotFound, "no file %q", id))
		return
	}
	f, err := a.db.File(r.Context(), id)
	if err != nil {
		a.fail(w, err)
		return
	}
	name, ct := model.FileName(id), f.File.ContentType
	if r.URL.Query().Get("thumbnail") != "" {
		if !f.File.Thumbnail {
			a.fail(w, model.Errorf(model.KindNotFound, "file %s has no thumbnail", id))
			return
		}
		name, ct = model.ThumbnailName(id), "image/jpeg"
	}
	in, err := a.Files.Open(r.Context(), name)
	if err != nil {
		if a.Files.Missing(err) {
			err = model.Errorf(model.KindNotFound, "file %s is not in this server's file store", id)
		}
		a.fail(w, err)
		return
	}
	defer func() { _ = in.Close() }()
	h := w.Header()
	h.Set("Content-Type", ct)
	h.Set("Content-Disposition", "attachment")
	h.Set("X-Content-Type-Options", "nosniff")
	h.Set("Content-Security-Policy", "sandbox; default-src 'none'")
	_, _ = io.Copy(w, in)
}
