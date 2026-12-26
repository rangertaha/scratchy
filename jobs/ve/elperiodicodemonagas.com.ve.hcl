job "elperiodicodemonagas.com.ve" {
  enabled  = false
  schedule = "1 3 * * *"
  topics   = ["society"]
  domains  = ["elperiodicodemonagas.com.ve"]
  start_urls = [
    "https://elperiodicodemonagas.com.ve/",
    "https://elperiodicodemonagas.com.ve/feed/",
    "https://elperiodicodemonagas.com.ve/comments/feed/",
    "https://elperiodicodemonagas.com.ve/monagas/feed/",
    "https://elperiodicodemonagas.com.ve/sucesos/feed/",
    "https://elperiodicodemonagas.com.ve/economia/feed/",
    "https://elperiodicodemonagas.com.ve/educacion/feed/",
    "https://elperiodicodemonagas.com.ve/venezuela/feed/",
    "https://elperiodicodemonagas.com.ve/mundo/feed/",
    "https://elperiodicodemonagas.com.ve/monagas/maturin/feed/",
    "https://elperiodicodemonagas.com.ve/entretenimiento/feed/",
    "https://elperiodicodemonagas.com.ve/politica/feed/",
    "https://elperiodicodemonagas.com.ve/salud/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["elperiodicodemonagas.com.ve"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/monagas/feed/$",
      "^/sucesos/feed/$",
      "^/economia/feed/$",
      "^/educacion/feed/$",
      "^/venezuela/feed/$",
      "^/mundo/feed/$",
      "^/monagas/maturin/feed/$",
      "^/entretenimiento/feed/$",
      "^/politica/feed/$",
      "^/salud/feed/$",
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
    country  = "VE"
    city     = "Monagas"
    wikidata = "Q205776"
  }
}
