job "amamishimbun.co.jp" {
  enabled  = false
  schedule = "35 9 * * *"
  domains  = ["amamishimbun.co.jp"]
  start_urls = [
    "https://amamishimbun.co.jp/",
    "https://amamishimbun.co.jp/feed/",
    "https://amamishimbun.co.jp/comments/feed/",
    "https://amamishimbun.co.jp/category/blog/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["amamishimbun.co.jp"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/category/blog/feed/$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/\\d+/\\d+/\\d+/\\d+/?$"]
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

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country  = "JP"
    city     = "Amami"
    wikidata = "Q453502"
  }
}
