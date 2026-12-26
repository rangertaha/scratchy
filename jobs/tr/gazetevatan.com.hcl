job "gazetevatan.com" {
  enabled  = false
  schedule = "36 12 * * *"
  topics   = ["arts and entertainment", "arts, culture, entertainment and media", "dance"]
  domains  = ["www.gazetevatan.com"]
  start_urls = [
    "http://www.gazetevatan.com/",
    "https://www.gazetevatan.com/adana/",
    "https://www.gazetevatan.com/adiyaman/",
    "https://www.gazetevatan.com/afyonkarahisar/",
    "https://www.gazetevatan.com/ankara/",
    "https://www.gazetevatan.com/antalya/",
    "https://www.gazetevatan.com/bursa/",
    "https://www.gazetevatan.com/denizli/",
    "https://www.gazetevatan.com/diyarbakir/",
    "https://www.gazetevatan.com/elazig/",
    "https://www.gazetevatan.com/eskisehir/",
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
