job "liberte-algerie.com" {
  enabled  = false
  schedule = "32 9 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["www.liberte-algerie.com"]
  start_urls = [
    "http://www.liberte-algerie.com/",
    "https://www.liberte-algerie.com/actualite",
    "https://www.liberte-algerie.com/economie",
    "https://www.liberte-algerie.com/radar",
    "https://www.liberte-algerie.com/culture",
    "https://www.liberte-algerie.com/sports",
    "https://www.liberte-algerie.com/entretien",
    "https://www.liberte-algerie.com/reportage",
    "https://www.liberte-algerie.com/enquete",
    "https://www.liberte-algerie.com/ar",
    "https://www.liberte-algerie.com/feed",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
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
    country = "DZ"
  }
}
