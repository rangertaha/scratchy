job "softbank.jp" {
  title      = "ソフトバンク"
  lang       = "ja"
  topics     = ["economy, business and finance"]
  domains    = ["softbank.jp"]
  start_urls = [
    "https://www.softbank.jp/",
    "https://www.softbank.jp/-/media/sb/sjp/RSS/PressReleaseNewsRss/PressReleaseNewsRss.rdf",
    "https://www.softbank.jp/-/media/sb/sjp/RSS/NoticeRss/NoticeRss.rdf",
    "https://www.softbank.jp/sbnews/rss/category/_%E4%BC%81%E6%A5%ADTOP",
  ]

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
    allow         = ["^/-/media/sb/sjp/RSS/PressReleaseNewsRss/PressReleaseNewsRss\\.rdf$", "^/-/media/sb/sjp/RSS/NoticeRss/NoticeRss\\.rdf$", "^/sbnews/rss/category/_%E4%BC%81%E6%A5%ADTOP$"]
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

  place {
    country = "JP"
  }
}
