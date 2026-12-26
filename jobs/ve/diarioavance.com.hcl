job "diarioavance.com" {
  schedule = "58 4 * * *"
  topics   = ["society"]
  domains  = ["diarioavance.com"]
  start_urls = [
    "http://diarioavance.com/",
    "https://diarioavance.com/feed/",
    "https://diarioavance.com/comments/feed/",
    "https://diarioavance.com/category/deportes/feed/",
    "https://diarioavance.com/category/consumo/feed/",
    "https://diarioavance.com/category/comunidad/feed/",
    "https://diarioavance.com/category/entretenimiento/feed/",
    "https://diarioavance.com/category/actualidad/feed/",
    "https://diarioavance.com/category/sucesos/feed/",
    "https://diarioavance.com/category/internacionales/feed/",
    "https://diarioavance.com/category/nacionales/feed/",
    "https://diarioavance.com/category/especiales/feed/",
    "https://diarioavance.com/author/periodistasavance/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["diarioavance.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/deportes/feed/$",
      "^/category/consumo/feed/$",
      "^/category/comunidad/feed/$",
      "^/category/entretenimiento/feed/$",
      "^/category/actualidad/feed/$",
      "^/category/sucesos/feed/$",
      "^/category/internacionales/feed/$",
      "^/category/nacionales/feed/$",
      "^/category/especiales/feed/$",
      "^/author/periodistasavance/feed/$",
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
    city     = "Los Teques"
    wikidata = "Q695631"
  }
}
