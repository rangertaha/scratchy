job "haberkocaeli.com" {
  enabled  = false
  schedule = "33 8 * * *"
  topics   = ["economy, business and finance"]
  domains  = ["haberkocaeli.com"]
  start_urls = [
    "https://haberkocaeli.com/",
    "https://haberkocaeli.com/comments/feed",
    "https://haberkocaeli.com/sample-page/feed",
    "https://haberkocaeli.com/kesfet/feed",
    "https://haberkocaeli.com/asayis/feed",
    "https://haberkocaeli.com/ekonomi/feed",
    "https://haberkocaeli.com/gundem/feed",
    "https://haberkocaeli.com/kocaelispor/feed",
    "https://haberkocaeli.com/yasam/feed",
    "https://haberkocaeli.com/dunya/feed",
    "https://haberkocaeli.com/siyaset/feed",
    "https://haberkocaeli.com/spor/feed",
    "https://haberkocaeli.com/cevre/feed",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["haberkocaeli.com"]
    allow = [
      "^/comments/feed$",
      "^/sample\\-page/feed$",
      "^/kesfet/feed$",
      "^/asayis/feed$",
      "^/ekonomi/feed$",
      "^/gundem/feed$",
      "^/kocaelispor/feed$",
      "^/yasam/feed$",
      "^/dunya/feed$",
      "^/siyaset/feed$",
      "^/spor/feed$",
      "^/cevre/feed$",
    ]
    content_types = ["xml"]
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
