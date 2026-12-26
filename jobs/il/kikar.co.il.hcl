job "kikar.co.il" {
  enabled  = false
  schedule = "4 3 * * *"
  domains  = ["www.kikar.co.il"]
  start_urls = [
    "https://www.kikar.co.il/",
    "https://www.kikar.co.il/feed",
    "https://www.kikar.co.il/category/hasidism/feed",
    "https://www.kikar.co.il/category/haredim/feed",
    "https://www.kikar.co.il/category/brenze/feed",
    "https://www.kikar.co.il/category/family/feed",
    "https://www.kikar.co.il/category/news/feed",
    "https://www.kikar.co.il/category/style/feed",
    "https://www.kikar.co.il/category/music/feed",
    "https://www.kikar.co.il/category/recipes/feed",
    "https://www.kikar.co.il/category/vehicle/feed",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.kikar.co.il"]
    allow = [
      "^/feed$",
      "^/category/hasidism/feed$",
      "^/category/haredim/feed$",
      "^/category/brenze/feed$",
      "^/category/family/feed$",
      "^/category/news/feed$",
      "^/category/style/feed$",
      "^/category/music/feed$",
      "^/category/recipes/feed$",
      "^/category/vehicle/feed$",
    ]
    content_types = ["xml"]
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
    country = "IL"
  }
}
