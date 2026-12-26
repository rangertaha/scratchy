job "elpais.com.co" {
  enabled  = false
  schedule = "37 12 * * *"
  topics = [
    "advertising",
    "economy, business and finance",
    "media and entertainment industry",
    "products and services",
  ]
  domains = ["www.elpais.com.co"]
  start_urls = [
    "http://www.elpais.com.co/",
    "https://www.elpais.com.co/suscripciones/",
    "https://www.elpais.com.co/entretenimiento/",
    "https://www.elpais.com.co/opinion/",
    "https://www.elpais.com.co/elecciones/",
    "https://www.elpais.com.co/valle/",
    "https://www.elpais.com.co/colombia/",
    "https://www.elpais.com.co/mundo/",
    "https://www.elpais.com.co/tecnologia/",
    "https://www.elpais.com.co/turismo/",
    "https://www.elpais.com.co/cultura/",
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
    country  = "CO"
    city     = "Cali"
    wikidata = "Q51103"
  }
}
