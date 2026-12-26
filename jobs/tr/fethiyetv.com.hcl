job "fethiyetv.com" {
  enabled  = false
  schedule = "55 20 * * *"
  domains  = ["www.fethiyetv.com"]
  start_urls = [
    "https://www.fethiyetv.com/",
    "https://www.fethiyetv.com/rss/",
    "https://www.fethiyetv.com/rss/kategori/fethiye/",
    "https://www.fethiyetv.com/rss/kategori/dunya/",
    "https://www.fethiyetv.com/rss/kategori/mugla/",
    "https://www.fethiyetv.com/rss/kategori/turkiye/",
    "https://www.fethiyetv.com/rss/kategori/seydikemer/",
    "https://www.fethiyetv.com/rss/kategori/spor/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.fethiyetv.com"]
    allow = [
      "^/rss/$",
      "^/rss/kategori/fethiye/$",
      "^/rss/kategori/dunya/$",
      "^/rss/kategori/mugla/$",
      "^/rss/kategori/turkiye/$",
      "^/rss/kategori/seydikemer/$",
      "^/rss/kategori/spor/$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/?$"]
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
    country = "TR"
  }
}
