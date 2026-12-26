job "jornalmapa.pt" {
  enabled  = false
  schedule = "25 8 * * *"
  domains  = ["www.jornalmapa.pt"]
  start_urls = [
    "https://www.jornalmapa.pt/",
    "https://www.jornalmapa.pt/feed/",
    "https://www.jornalmapa.pt/comments/feed/",
    "https://www.jornalmapa.pt/contacto/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.jornalmapa.pt"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/contacto/feed/$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    city     = "Lisbon"
    wikidata = "Q597"
  }
}
