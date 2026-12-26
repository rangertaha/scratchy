job "izmirgundem.com" {
  enabled  = false
  schedule = "10 12 * * *"
  domains  = ["izmirgundem.com"]
  start_urls = [
    "https://izmirgundem.com/",
    "https://izmirgundem.com/kategori/gundem",
    "https://izmirgundem.com/kategori/spor",
    "https://izmirgundem.com/kategori/ekonomi",
    "https://izmirgundem.com/kategori/kultur",
    "https://izmirgundem.com/kategori/saglik",
    "https://izmirgundem.com/kategori/teknoloji",
    "https://izmirgundem.com/ilceler",
    "https://izmirgundem.com/hakkimizda",
    "https://izmirgundem.com/iletisim",
    "https://izmirgundem.com/gizlilik",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/gizlilik$", "^/hakkimizda$", "^/ilceler$", "^/iletisim$"]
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
    country = "TR"
  }
}
