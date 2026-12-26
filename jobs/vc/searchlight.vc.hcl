job "searchlight.vc" {
  enabled  = false
  schedule = "1 21 * * *"
  domains  = ["www.searchlight.vc"]
  start_urls = [
    "https://www.searchlight.vc/",
    "https://www.searchlight.vc/searchlight/news",
    "https://www.searchlight.vc/category/news/",
    "https://www.searchlight.vc/category/features/",
    "https://www.searchlight.vc/category/sports/",
    "https://www.searchlight.vc/category/editorial/",
    "https://www.searchlight.vc/category/bassy/",
    "https://www.searchlight.vc/category/tribute/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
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
    country  = "VC"
    city     = "Kingstown"
    wikidata = "Q41474"
  }
}
