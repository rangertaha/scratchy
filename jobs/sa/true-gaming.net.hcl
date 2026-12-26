job "true-gaming.net" {
  enabled  = false
  schedule = "7 17 * * *"
  topics   = ["game", "leisure", "lifestyle and leisure", "tile game"]
  domains  = ["www.true-gaming.net"]
  start_urls = [
    "https://www.true-gaming.net/",
    "https://www.true-gaming.net/home/feed/",
    "https://www.true-gaming.net/home/comments/feed/",
    "https://www.true-gaming.net/home/privacy/feed/",
    "https://www.true-gaming.net/home/releases/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.true-gaming.net"]
    allow         = ["^/home/feed/$", "^/home/comments/feed/$", "^/home/privacy/feed/$", "^/home/releases/feed/$"]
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
    country = "SA"
  }
}
