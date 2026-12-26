job "karmadio.ir" {
  enabled  = false
  schedule = "21 5 * * *"
  domains  = ["karmadio.ir"]
  start_urls = [
    "https://karmadio.ir/",
    "https://karmadio.ir/feed/",
    "https://karmadio.ir/comments/feed/",
    "https://karmadio.ir/movie/feed/",
    "https://karmadio.ir/entertainment/feed/",
    "https://karmadio.ir/news/feed/",
    "https://karmadio.ir/technology/feed/",
    "https://karmadio.ir/flowers/feed/",
    "https://karmadio.ir/fashion/feed/",
    "https://karmadio.ir/health/feed/",
    "https://karmadio.ir/travel/feed/",
    "https://karmadio.ir/recipe/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["karmadio.ir"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/movie/feed/$",
      "^/entertainment/feed/$",
      "^/news/feed/$",
      "^/technology/feed/$",
      "^/flowers/feed/$",
      "^/fashion/feed/$",
      "^/health/feed/$",
      "^/travel/feed/$",
      "^/recipe/feed/$",
    ]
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
    country = "IR"
  }
}
