job "dunya.com" {
  schedule = "46 19 * * *"
  domains  = ["www.dunya.com"]
  start_urls = [
    "https://www.dunya.com/",
    "https://www.dunya.com/finans",
    "https://www.dunya.com/finans/borsa",
    "https://www.dunya.com/finans/doviz",
    "https://www.dunya.com/finans/altin",
    "https://www.dunya.com/finans/emtia",
    "https://www.dunya.com/finans/faiz",
    "https://www.dunya.com/ekonomi",
    "https://www.dunya.com/ihracat",
    "https://www.dunya.com/dunya",
    "https://www.dunya.com/enerji",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/finans/altin$", "^/finans/borsa$", "^/finans/doviz$", "^/finans/emtia$", "^/finans/faiz$"]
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
