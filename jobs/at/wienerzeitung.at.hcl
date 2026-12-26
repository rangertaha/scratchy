job "wienerzeitung.at" {
  enabled    = false
  schedule   = "55 5 * * *"
  topics     = ["arts, culture, entertainment and media", "mass media", "newspaper"]
  domains    = ["www.wienerzeitung.at"]
  start_urls = ["https://www.wienerzeitung.at/", "https://www.wienerzeitung.at/rss.xml"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.wienerzeitung.at"]
    allow         = ["^/rss\\.xml$"]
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
    country  = "AT"
    city     = "Vienna"
    wikidata = "Q1741"
  }
}
