job "nepalitimes.com" {
  enabled    = false
  schedule   = "40 7 * * *"
  topics     = ["arts, culture, entertainment and media", "culture", "language", "society"]
  domains    = ["nepalitimes.com"]
  start_urls = ["http://nepalitimes.com/", "https://nepalitimes.com/feed"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["nepalitimes.com"]
    allow         = ["^/feed$"]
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
    country  = "NP"
    city     = "Kathmandu"
    wikidata = "Q3037"
  }
}
