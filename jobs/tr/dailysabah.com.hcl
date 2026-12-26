job "dailysabah.com" {
  schedule = "34 17 * * *"
  domains  = ["www.dailysabah.com"]
  start_urls = [
    "http://www.dailysabah.com/",
    "https://www.dailysabah.com/politics",
    "https://www.dailysabah.com/diplomacy",
    "https://www.dailysabah.com/legislation",
    "https://www.dailysabah.com/elections",
    "https://www.dailysabah.com/turkiye",
    "https://www.dailysabah.com/istanbul",
    "https://www.dailysabah.com/education",
    "https://www.dailysabah.com/investigations",
    "https://www.dailysabah.com/minorities",
    "https://www.dailysabah.com/diaspora",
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
    country = "TR"
  }
}
