job "vesty.co.il" {
  enabled  = false
  schedule = "28 15 * * *"
  domains  = ["www.vesty.co.il"]
  start_urls = [
    "https://www.vesty.co.il/",
    "https://www.vesty.co.il/main",
    "https://www.vesty.co.il/main/news",
    "https://www.vesty.co.il/main/opinions",
    "https://www.vesty.co.il/main/community",
    "https://www.vesty.co.il/main/sports",
    "https://www.vesty.co.il/main/tourism",
    "https://www.vesty.co.il/main/food",
    "https://www.vesty.co.il/weather",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/main$",
      "^/main/community$",
      "^/main/food$",
      "^/main/news$",
      "^/main/opinions$",
      "^/main/sports$",
      "^/main/tourism$",
      "^/weather$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
