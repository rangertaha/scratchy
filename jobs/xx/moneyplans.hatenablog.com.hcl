job "moneyplans.hatenablog.com" {
  title      = "普通の会社員でも40代で純資産1億円。金融リテラシーで人生が変わった実録ブログ──FP2級から始める資産形成のリアル──"
  lang       = "ja"
  topics     = ["economy, business and finance"]
  domains    = ["moneyplans.hatenablog.com"]
  start_urls = ["https://moneyplans.hatenablog.com/", "https://moneyplans.hatenablog.com/feed"]

  rule {
    id = "articles"
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  rule {
    id            = "feeds"
    allow         = ["^/feed$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
