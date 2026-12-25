package store

import (
	"context"
	"errors"
	"time"

	"gorm.io/gorm"
	"gorm.io/gorm/clause"

	"github.com/rangertaha/scratchy/internal/model"
	"github.com/rangertaha/scratchy/internal/weburl"
)

// fileRow is a downloaded file. What it holds is in the file store.
type fileRow struct {
	ID          string `gorm:"primaryKey;size:64"`
	ContentType string `gorm:"not null;default:''"`
	Size        int64  `gorm:"not null"`
	Created     int64  `gorm:"index;not null"`
	Width       int    `gorm:"not null;default:0"`
	Height      int    `gorm:"not null;default:0"`
	Thumbnail   bool   `gorm:"not null;default:false"`
}

func (fileRow) TableName() string { return "file" }

func (r fileRow) file() *model.File {
	return &model.File{ID: r.ID, ContentType: r.ContentType, Size: r.Size, Created: time.UnixMicro(r.Created).UTC(), Width: r.Width, Height: r.Height, Thumbnail: r.Thumbnail}
}

// fileURLRow is what a URL held when it was last downloaded.
type fileURLRow struct {
	FP      string `gorm:"primaryKey;size:64"`
	URL     string `gorm:"not null"`
	File    string `gorm:"index;size:64;not null"`
	Fetched int64  `gorm:"not null"`
}

func (fileURLRow) TableName() string { return "file_url" }

// itemFileRow links an item to its files, many to many.
type itemFileRow struct {
	Seq   uint64 `gorm:"primaryKey;autoIncrement"`
	Item  string `gorm:"uniqueIndex:idx_item_file,priority:1;size:64;not null"`
	Prop  string `gorm:"uniqueIndex:idx_item_file,priority:2;not null"`
	FP    string `gorm:"uniqueIndex:idx_item_file,priority:3;size:64;not null"`
	URL   string `gorm:"not null"`
	Job   string `gorm:"index;size:32;not null"`
	File  string `gorm:"index;size:64;not null;default:''"`
	Error string `gorm:"not null;default:''"`
}

func (itemFileRow) TableName() string { return "item_file" }

// FileAt returns the file that a URL held, if that was seen since a time.
func (s *Store) FileAt(ctx context.Context, url string, since time.Time) (*model.File, error) {
	db := s.db.WithContext(ctx)
	var u fileURLRow
	err := db.Where("fp = ? AND fetched >= ?", weburl.Fingerprint(url), since.UnixMicro()).Take(&u).Error
	if err == nil {
		var f fileRow
		if err = db.Where("id = ?", u.File).Take(&f).Error; err == nil {
			return f.file(), nil
		}
	}
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, nil
	}
	return nil, err
}

// Attach links an item to a file, or says why it has none. fresh means that the
// file was downloaded just now.
func (s *Store) Attach(ctx context.Context, a model.Attached, fresh bool) error {
	now := time.Now().UnixMicro()
	fp := weburl.Fingerprint(a.URL)
	return s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		row := itemFileRow{Item: a.Item, Prop: a.Prop, FP: fp, URL: a.URL, Job: a.Job, Error: a.Error}
		if a.File != nil {
			row.File = a.File.ID
			if fresh {
				f := fileRow{ID: a.File.ID, ContentType: a.File.ContentType, Size: a.File.Size, Created: now}
				if err := tx.Clauses(clause.OnConflict{DoNothing: true}).Create(&f).Error; err != nil {
					return err
				}
				u := fileURLRow{FP: fp, URL: a.URL, File: a.File.ID, Fetched: now}
				if err := tx.Clauses(clause.OnConflict{UpdateAll: true}).Create(&u).Error; err != nil {
					return err
				}
			} else if err := tx.Where("id = ?", a.File.ID).Take(&fileRow{}).Error; errors.Is(err, gorm.ErrRecordNotFound) {
				return model.Errorf(model.KindConflict, "file %s was removed in the meantime", a.File.ID)
			} else if err != nil {
				return err
			}
		}
		return tx.Clauses(clause.OnConflict{Columns: []clause.Column{{Name: "item"}, {Name: "prop"}, {Name: "fp"}},
			DoUpdates: clause.AssignmentColumns([]string{"file", "error"})}).Create(&row).Error
	})
}

// SetImage saves what was found out about an image.
func (s *Store) SetImage(ctx context.Context, f model.File) error {
	return s.db.WithContext(ctx).Model(&fileRow{}).Where("id = ?", f.ID).
		Updates(map[string]any{"width": f.Width, "height": f.Height, "thumbnail": f.Thumbnail}).Error
}

// File returns a file and some of the items that have it.
func (s *Store) File(ctx context.Context, id string, items int) (*model.File, []model.Record, error) {
	db := s.db.WithContext(ctx)
	var f fileRow
	if err := db.Where("id = ?", id).Take(&f).Error; errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, nil, model.Errorf(model.KindNotFound, "no file %q", id)
	} else if err != nil {
		return nil, nil, err
	}
	var rows []itemRow
	if err := db.Omit("vector").Where("uid IN (?)", db.Model(&itemFileRow{}).Select("item").Where("file = ?", id)).Order("seq DESC").Limit(items).Find(&rows).Error; err != nil {
		return nil, nil, err
	}
	out := make([]model.Record, 0, len(rows))
	for _, r := range rows {
		rec, err := r.record()
		if err != nil {
			return nil, nil, err
		}
		out = append(out, rec)
	}
	return f.file(), out, nil
}

// attach adds their files to some records.
func attach(db *gorm.DB, records []model.Record) error {
	const most = 500 // SQLite takes only so many values
	for from := 0; from < len(records); from += most {
		part := records[from:min(from+most, len(records))]
		at := map[string]int{}
		ids := make([]string, len(part))
		for i, r := range part {
			at[r.ID], ids[i] = i, r.ID
		}
		var links []itemFileRow
		if err := db.Where("item IN ?", ids).Order("seq").Find(&links).Error; err != nil {
			return err
		}
		if len(links) == 0 {
			continue
		}
		var files []fileRow
		if err := db.Where("id IN (?)", db.Model(&itemFileRow{}).Select("file").Where("item IN ?", ids)).Find(&files).Error; err != nil {
			return err
		}
		by := map[string]*model.File{}
		for _, f := range files {
			by[f.ID] = f.file()
		}
		for _, l := range links {
			r := &part[at[l.Item]]
			r.Files = append(r.Files, model.Attached{Prop: l.Prop, URL: l.URL, Error: l.Error, File: by[l.File]})
		}
	}
	return nil
}

// ForgetFiles removes up to limit files that are older than before and that no
// item has, and returns their ids.
func (s *Store) ForgetFiles(ctx context.Context, before time.Time, limit int) (ids []string, err error) {
	err = s.db.WithContext(ctx).Transaction(func(tx *gorm.DB) error {
		if err := tx.Model(&fileRow{}).Where("created < ? AND NOT EXISTS (?)", before.UnixMicro(),
			tx.Model(&itemFileRow{}).Select("1").Where("item_file.file = file.id")).Order("created").Limit(limit).Pluck("id", &ids).Error; err != nil || len(ids) == 0 {
			return err
		}
		return errors.Join(tx.Where("file IN ?", ids).Delete(&fileURLRow{}).Error, tx.Where("id IN ?", ids).Delete(&fileRow{}).Error)
	})
	return ids, err
}
