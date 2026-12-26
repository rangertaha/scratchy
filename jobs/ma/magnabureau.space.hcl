job "magnabureau.space" {
  enabled  = false
  schedule = "52 13 * * *"
  topics   = ["election", "politics and government"]
  domains  = ["magnabureau.space"]
  start_urls = [
    "https://magnabureau.space/",
    "https://magnabureau.space/feed.xml",
    "https://magnabureau.space/fr/feed.xml",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["magnabureau.space"]
    allow         = ["^/feed\\.xml$", "^/fr/feed\\.xml$"]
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
    country = "MA"
  }
}
