job "yenisafak.com" {
  enabled  = false
  schedule = "39 17 * * *"
  domains  = ["www.yenisafak.com"]
  start_urls = [
    "http://www.yenisafak.com/",
    "https://www.yenisafak.com/gundem",
    "https://www.yenisafak.com/dunya",
    "https://www.yenisafak.com/yazarlar",
    "https://www.yenisafak.com/spor",
    "https://www.yenisafak.com/ekonomi",
    "https://www.yenisafak.com/teknoloji",
    "https://www.yenisafak.com/hayat",
    "https://www.yenisafak.com/video",
    "https://www.yenisafak.com/galeri",
    "https://www.yenisafak.com/kurumsal/iletisim",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/kurumsal/iletisim$"]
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
