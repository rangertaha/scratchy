job "entarabi.com" {
  enabled  = false
  schedule = "56 2 * * *"
  domains  = ["entarabi.com"]
  start_urls = [
    "https://entarabi.com/",
    "https://entarabi.com/feed/",
    "https://entarabi.com/comments/feed/",
    "https://entarabi.com/opinion/feed/",
    "https://entarabi.com/fintech/feed/",
    "https://entarabi.com/startups/feed/",
    "https://entarabi.com/venture/feed/",
    "https://entarabi.com/ai/feed/",
    "https://entarabi.com/en/feed/",
    "https://entarabi.com/en/comments/feed/",
    "https://entarabi.com/world/feed/",
    "https://entarabi.com/en/videos/feed/",
    "https://entarabi.com/events/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["entarabi.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/opinion/feed/$",
      "^/fintech/feed/$",
      "^/startups/feed/$",
      "^/venture/feed/$",
      "^/ai/feed/$",
      "^/en/feed/$",
      "^/en/comments/feed/$",
      "^/world/feed/$",
      "^/en/videos/feed/$",
      "^/events/feed/$",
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
    country = "SA"
  }
}
