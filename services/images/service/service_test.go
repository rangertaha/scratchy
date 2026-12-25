package service

import (
	"bytes"
	"encoding/binary"
	"hash/crc32"
	"image"
	"image/color"
	"image/png"
	"testing"
)

func TestLook(t *testing.T) {
	src := image.NewNRGBA(image.Rect(0, 0, 400, 100))
	src.Set(5, 5, color.NRGBA{255, 0, 0, 255})
	var b bytes.Buffer
	if err := png.Encode(&b, src); err != nil {
		t.Fatal(err)
	}
	f, thumb, err := Look(b.Bytes(), 200)
	if err != nil || f.Width != 400 || f.Height != 100 {
		t.Fatalf("%+v, %v", f, err)
	}
	small, kind, err := image.Decode(bytes.NewReader(thumb))
	if err != nil || kind != "jpeg" || small.Bounds().Dx() != 200 || small.Bounds().Dy() != 50 {
		t.Errorf("thumbnail %v %v, %v", kind, small.Bounds(), err)
	}
	// What is transparent becomes white and not black.
	if r, _, _, _ := small.At(150, 25).RGBA(); r < 0xf000 {
		t.Errorf("background %x", r)
	}
	if _, thumb, err := Look(b.Bytes(), 0); err != nil || thumb != nil {
		t.Errorf("without thumbnails: %d bytes, %v", len(thumb), err)
	}
	if f, _, err := Look([]byte("<svg/>"), 200); err == nil || f.Width != 0 {
		t.Errorf("an SVG: %+v, %v", f, err)
	}
	// A small file that claims to be 60000 pixels wide and high.
	bomb := bytes.Clone(b.Bytes())
	binary.BigEndian.PutUint32(bomb[16:], 60000)
	binary.BigEndian.PutUint32(bomb[20:], 60000)
	binary.BigEndian.PutUint32(bomb[29:], crc32.ChecksumIEEE(bomb[12:29]))
	if f, thumb, err := Look(bomb, 200); err == nil || thumb != nil || f.Width != 60000 {
		t.Errorf("a huge image: %+v, %v", f, err)
	}
}
