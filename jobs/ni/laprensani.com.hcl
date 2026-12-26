job "laprensani.com" {
  enabled  = false
  schedule = "17 22 * * *"
  topics   = ["society"]
  domains  = ["www.laprensani.com"]
  start_urls = [
    "https://www.laprensani.com/",
    "https://www.laprensani.com/feed",
    "https://www.laprensani.com/internacionales/feed",
    "https://www.laprensani.com/suplemento/empresariales/feed",
    "https://www.laprensani.com/nacionales/feed",
    "https://www.laprensani.com/tag/nicasporelmundo/feed",
    "https://www.laprensani.com/vida/feed",
    "https://www.laprensani.com/magazine/feed/",
    "https://www.laprensani.com/magazine/comments/feed/",
    "https://www.laprensani.com/sucesos/feed",
    "https://www.laprensani.com/economia/feed",
    "https://www.laprensani.com/politica/feed",
    "https://www.laprensani.com/deportes/feed",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.laprensani.com"]
    allow = [
      "^/feed$",
      "^/internacionales/feed$",
      "^/suplemento/empresariales/feed$",
      "^/nacionales/feed$",
      "^/tag/nicasporelmundo/feed$",
      "^/vida/feed$",
      "^/magazine/feed/$",
      "^/magazine/comments/feed/$",
      "^/sucesos/feed$",
      "^/economia/feed$",
      "^/politica/feed$",
      "^/deportes/feed$",
    ]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/\\d+/\\d+/\\d+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country  = "NI"
    city     = "Managua"
    wikidata = "Q3274"
  }
}
