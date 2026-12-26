job "vijesti.me" {
  enabled    = false
  schedule   = "39 23 * * *"
  topics     = ["sport"]
  domains    = ["www.vijesti.me"]
  start_urls = ["http://www.vijesti.me/", "https://www.vijesti.me/rss"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.vijesti.me"]
    allow         = ["^/rss$"]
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
    country  = "ME"
    city     = "Podgorica"
    wikidata = "Q23564"
  }
}
