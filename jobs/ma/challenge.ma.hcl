job "challenge.ma" {
  schedule = "31 11 * * *"
  topics   = ["economy, business and finance", "products and services"]
  domains  = ["www.challenge.ma"]
  start_urls = [
    "http://www.challenge.ma/",
    "https://www.challenge.ma/feed/",
    "https://www.challenge.ma/feed/atom/",
    "https://www.challenge.ma/comments/feed/",
    "https://www.challenge.ma/decideurs/feed/",
    "https://www.challenge.ma/interview/feed/",
    "https://www.challenge.ma/decideurs/interviews/feed/",
    "https://www.challenge.ma/magazine/societe/feed/",
    "https://www.challenge.ma/magazine/feed/",
    "https://www.challenge.ma/bourse/feed/",
    "https://www.challenge.ma/actualites/scanner/feed/",
    "https://www.challenge.ma/dossier/feed/",
    "https://www.challenge.ma/magazine/culture/feed/",
    "https://www.challenge.ma/magazine/sport/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.challenge.ma"]
    allow = [
      "^/feed/$",
      "^/feed/atom/$",
      "^/comments/feed/$",
      "^/decideurs/feed/$",
      "^/interview/feed/$",
      "^/decideurs/interviews/feed/$",
      "^/magazine/societe/feed/$",
      "^/magazine/feed/$",
      "^/bourse/feed/$",
      "^/actualites/scanner/feed/$",
      "^/dossier/feed/$",
      "^/magazine/culture/feed/$",
      "^/magazine/sport/feed/$",
    ]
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
