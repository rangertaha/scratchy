job "lasnoticiasdemalleco.cl" {
  enabled  = false
  schedule = "6 18 * * *"
  topics   = ["society"]
  domains  = ["lasnoticiasdemalleco.cl"]
  start_urls = [
    "https://lasnoticiasdemalleco.cl/",
    "https://lasnoticiasdemalleco.cl/feed/",
    "https://lasnoticiasdemalleco.cl/comments/feed/",
    "https://lasnoticiasdemalleco.cl/category/nacional/feed/",
    "https://lasnoticiasdemalleco.cl/category/economia/feed/",
    "https://lasnoticiasdemalleco.cl/category/policial/feed/",
    "https://lasnoticiasdemalleco.cl/category/internacional/feed/",
    "https://lasnoticiasdemalleco.cl/category/entrevistas/feed/",
    "https://lasnoticiasdemalleco.cl/category/miscelaneo/feed/",
    "https://lasnoticiasdemalleco.cl/category/educacion/feed/",
    "https://lasnoticiasdemalleco.cl/category/deportes/feed/",
    "https://lasnoticiasdemalleco.cl/category/politica/feed/",
    "https://lasnoticiasdemalleco.cl/category/sucesos/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["lasnoticiasdemalleco.cl"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/nacional/feed/$",
      "^/category/economia/feed/$",
      "^/category/policial/feed/$",
      "^/category/internacional/feed/$",
      "^/category/entrevistas/feed/$",
      "^/category/miscelaneo/feed/$",
      "^/category/educacion/feed/$",
      "^/category/deportes/feed/$",
      "^/category/politica/feed/$",
      "^/category/sucesos/feed/$",
    ]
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
    country  = "CL"
    city     = "Victoria"
    wikidata = "Q200999"
  }
}
