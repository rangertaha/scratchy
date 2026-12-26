job "jornaldeleiria.pt" {
  enabled    = false
  schedule   = "46 20 * * *"
  domains    = ["www.jornaldeleiria.pt"]
  start_urls = ["https://www.jornaldeleiria.pt/", "https://www.jornaldeleiria.pt/rss-feed"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.jornaldeleiria.pt"]
    allow         = ["^/rss\\-feed$"]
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
    country  = "PT"
    city     = "Leiria"
    wikidata = "Q206933"
  }
}
