job "turkiyegazetesi.com.tr" {
  enabled  = false
  schedule = "9 1 * * *"
  domains  = ["www.turkiyegazetesi.com.tr"]
  start_urls = [
    "http://www.turkiyegazetesi.com.tr/",
    "https://www.turkiyegazetesi.com.tr/rss/son-dakika-haberleri",
    "https://www.turkiyegazetesi.com.tr/rss",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.turkiyegazetesi.com.tr"]
    allow         = ["^/rss/son\\-dakika\\-haberleri$", "^/rss$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
