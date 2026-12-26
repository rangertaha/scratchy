job "takvim.com.tr" {
  enabled  = false
  schedule = "30 17 * * *"
  domains  = ["www.takvim.com.tr"]
  start_urls = [
    "http://www.takvim.com.tr/",
    "https://www.takvim.com.tr/rss/anasayfa",
    "https://www.takvim.com.tr/rss/yasam",
    "https://www.takvim.com.tr/rss/spor",
    "https://www.takvim.com.tr/rss/guncel",
    "https://www.takvim.com.tr/rss/ekonomi",
    "https://www.takvim.com.tr/rss/televizyon",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.takvim.com.tr"]
    allow = [
      "^/rss/anasayfa$",
      "^/rss/yasam$",
      "^/rss/spor$",
      "^/rss/guncel$",
      "^/rss/ekonomi$",
      "^/rss/televizyon$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/\\d+/\\d+/\\d+/[a-z0-9-]+/?$"]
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
