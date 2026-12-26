job "albiladpress.com" {
  enabled  = false
  schedule = "44 1 * * *"
  domains  = ["www.albiladpress.com"]
  start_urls = [
    "https://www.albiladpress.com/",
    "https://www.albiladpress.com/login",
    "https://www.albiladpress.com/videos",
    "https://www.albiladpress.com/news/bahrain",
    "https://www.albiladpress.com/news/finance",
    "https://www.albiladpress.com/news/spaces",
    "https://www.albiladpress.com/news/sport",
    "https://www.albiladpress.com/news/cars",
    "https://www.albiladpress.com/news/gamer",
    "https://www.albiladpress.com/magazines",
    "https://www.albiladpress.com/archive",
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
    country = "BH"
  }
}
