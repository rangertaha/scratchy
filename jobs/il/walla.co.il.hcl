job "walla.co.il" {
  enabled  = false
  schedule = "18 15 * * *"
  domains  = ["www.walla.co.il"]
  start_urls = [
    "https://www.walla.co.il/",
    "https://www.walla.co.il/news",
    "https://www.walla.co.il/news/military",
    "https://www.walla.co.il/news/israel",
    "https://www.walla.co.il/news/politics",
    "https://www.walla.co.il/news/world",
    "https://www.walla.co.il/entertainment",
    "https://www.walla.co.il/entertainment/moviesreview",
    "https://www.walla.co.il/entertainment/eurovision",
    "https://www.walla.co.il/entertainment/music",
    "https://www.walla.co.il/entertainment/cinema",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/entertainment$",
      "^/entertainment/cinema$",
      "^/entertainment/eurovision$",
      "^/entertainment/moviesreview$",
      "^/entertainment/music$",
      "^/news$",
      "^/news/israel$",
      "^/news/military$",
      "^/news/politics$",
      "^/news/world$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/\\d+/?$"]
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
