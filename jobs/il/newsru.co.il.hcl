job "newsru.co.il" {
  enabled  = false
  schedule = "37 16 * * *"
  domains  = ["www.newsru.co.il"]
  start_urls = [
    "https://www.newsru.co.il/",
    "https://www.newsru.co.il/il/www/news/top",
    "https://www.newsru.co.il/il/www/news/all",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.newsru.co.il"]
    allow         = ["^/il/www/news/top$", "^/il/www/news/all$"]
    content_types = ["xml"]
  }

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
    country = "IL"
  }
}
