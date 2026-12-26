job "elfinanciero.com.mx" {
  enabled  = false
  schedule = "15 2 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["www.elfinanciero.com.mx"]
  start_urls = [
    "http://www.elfinanciero.com.mx/",
    "https://www.elfinanciero.com.mx/economia",
    "https://www.elfinanciero.com.mx/mercados",
    "https://www.elfinanciero.com.mx/nacional",
    "https://www.elfinanciero.com.mx/opinion",
    "https://www.elfinanciero.com.mx/tv",
    "https://www.elfinanciero.com.mx/FoxSports",
    "https://www.elfinanciero.com.mx/estados",
    "https://www.elfinanciero.com.mx/empresas",
    "https://www.elfinanciero.com.mx/salud",
    "https://www.elfinanciero.com.mx/suplementos",
  ]

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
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
    country  = "MX"
    city     = "Mexico City"
    wikidata = "Q1489"
  }
}
