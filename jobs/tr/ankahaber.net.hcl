job "ankahaber.net" {
  enabled  = false
  schedule = "22 14 * * *"
  domains  = ["ankahaber.net"]
  start_urls = [
    "http://ankahaber.net/",
    "https://ankahaber.net/kategori/sondakika",
    "https://ankahaber.net/kategori/gundem",
    "https://ankahaber.net/kategori/ekonomi",
    "https://ankahaber.net/kategori/dunya",
    "https://ankahaber.net/kategori/bulten",
    "https://ankahaber.net/kategori/videolar",
    "https://ankahaber.net/kategori/spor",
    "https://ankahaber.net/kategori/yazarlar",
    "https://ankahaber.net/iletisim",
    "https://ankahaber.net/tarihce",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/iletisim$", "^/tarihce$"]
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
