// Package service is the images service: it measures downloaded images and makes
// a small version of each.
package service

import (
	"bytes"
	"context"
	"errors"
	"image"
	"image/color"
	"image/jpeg"
	"time"

	_ "image/gif" // formats it reads
	_ "image/png"

	"golang.org/x/image/draw"
	_ "golang.org/x/image/webp"

	"github.com/rangertaha/scratchy/internal/bus"
	"github.com/rangertaha/scratchy/internal/micro"
	"github.com/rangertaha/scratchy/internal/model"
	imagesclient "github.com/rangertaha/scratchy/internal/services/images/client"
	storeclient "github.com/rangertaha/scratchy/internal/services/store/client"
)

// maxPixels is the largest image that is opened. A small file can claim to be
// a huge one, which would take all memory.
const maxPixels = 50_000_000

// Run runs the service.
func Run(ctx context.Context, env *micro.Env, ready func()) error {
	db := storeclient.New(env.Bus)
	results := env.Metrics.Counter("images_total", "Images looked at, by what came of it.", "result")
	took := env.Metrics.Seconds("image_seconds", "Time taken to read an image and make its thumbnail.")
	return bus.Work(ctx, env.Bus, bus.Worker[imagesclient.Image]{
		Kind: imagesclient.KindImage, Workers: env.Config.Workers.Images, Timeout: time.Minute, Meter: env.Meter,
		Handle: func(ctx context.Context, i imagesclient.Image) error {
			data, err := env.Files.Read(ctx, model.FileName(i.File))
			if env.Files.Missing(err) {
				results.WithLabelValues("missing").Inc()
				env.Log.Warn("a file is not in this server's file store", "file", i.File)
				return nil
			}
			if err != nil {
				return err
			}
			start := time.Now()
			f, thumb, err := Look(data, env.Config.Images.Thumbnail)
			took.WithLabelValues().Observe(time.Since(start).Seconds())
			if f.Width == 0 {
				// An SVG, an AVIF or no image at all. The file is kept as it is.
				results.WithLabelValues("unknown").Inc()
				return nil
			}
			f.ID = i.File
			if err == nil && thumb != nil {
				if err := env.Files.Write(ctx, model.ThumbnailName(i.File), "image/jpeg", bytes.NewReader(thumb)); err != nil {
					return err
				}
				f.Thumbnail = true
			}
			results.WithLabelValues(map[bool]string{true: "read", false: "broken"}[err == nil]).Inc()
			return db.SetImage(ctx, f)
		},
		Dead: func(context.Context, imagesclient.Image, error) error { return nil },
	}, ready)
}

// Look measures an image and makes a JPEG of it whose longer side is at most
// size. With size 0 it only measures. The width is 0 for what is no image that
// it can read.
func Look(data []byte, size int) (f model.File, thumb []byte, err error) {
	c, _, err := image.DecodeConfig(bytes.NewReader(data))
	if err != nil {
		return f, nil, err
	}
	f.Width, f.Height = c.Width, c.Height
	if size == 0 {
		return f, nil, nil
	}
	if c.Width <= 0 || c.Height <= 0 || int64(c.Width)*int64(c.Height) > maxPixels {
		return f, nil, errors.New("the image is too large to open")
	}
	img, _, err := image.Decode(bytes.NewReader(data))
	if err != nil {
		return f, nil, err
	}
	b := img.Bounds()
	w, h := b.Dx(), b.Dy()
	if long := max(w, h); long > size {
		w, h = max(1, w*size/long), max(1, h*size/long)
	}
	small := image.NewRGBA(image.Rect(0, 0, w, h))
	// JPEG has no transparency.
	draw.Draw(small, small.Bounds(), image.NewUniform(color.White), image.Point{}, draw.Src)
	draw.ApproxBiLinear.Scale(small, small.Bounds(), img, b, draw.Over, nil)
	var out bytes.Buffer
	if err := jpeg.Encode(&out, small, &jpeg.Options{Quality: 80}); err != nil {
		return f, nil, err
	}
	return f, out.Bytes(), nil
}
