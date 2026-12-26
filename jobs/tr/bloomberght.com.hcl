job "bloomberght.com" {
  enabled  = false
  schedule = "30 17 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["www.bloomberght.com"]
  start_urls = [
    "http://www.bloomberght.com/",
    "https://www.bloomberght.com/tv",
    "https://www.bloomberght.com/piyasalar",
    "https://www.bloomberght.com/borsa",
    "https://www.bloomberght.com/borsa/hisseler",
    "https://www.bloomberght.com/borsa/endeksler",
    "https://www.bloomberght.com/alternatif",
    "https://www.bloomberght.com/doviz",
    "https://www.bloomberght.com/doviz/dolar",
    "https://www.bloomberght.com/doviz/euro",
    "https://www.bloomberght.com/doviz/pariteler",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/borsa/endeksler$",
      "^/borsa/hisseler$",
      "^/doviz/dolar$",
      "^/doviz/euro$",
      "^/doviz/pariteler$",
    ]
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
