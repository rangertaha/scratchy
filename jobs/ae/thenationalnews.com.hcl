job "thenationalnews.com" {
  enabled  = false
  schedule = "54 11 * * *"
  domains  = ["www.thenationalnews.com"]
  start_urls = [
    "https://www.thenationalnews.com/",
    "https://www.thenationalnews.com/profile/",
    "https://www.thenationalnews.com/signin/",
    "https://www.thenationalnews.com/news/",
    "https://www.thenationalnews.com/news/uae/",
    "https://www.thenationalnews.com/news/gulf/",
    "https://www.thenationalnews.com/news/mena/",
    "https://www.thenationalnews.com/news/us/",
    "https://www.thenationalnews.com/news/uk/",
    "https://www.thenationalnews.com/news/europe/",
    "https://www.thenationalnews.com/news/asia/",
  ]

  rule {
    id    = "start"
    allow = ["^/$", "^/news/$", "^/profile/$", "^/signin/$"]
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
    country = "AE"
  }
}
