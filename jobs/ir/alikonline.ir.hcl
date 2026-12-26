job "alikonline.ir" {
  enabled  = false
  schedule = "3 9 * * *"
  domains  = ["alikonline.ir"]
  start_urls = [
    "https://alikonline.ir/",
    "https://alikonline.ir/feed",
    "https://alikonline.ir/comments/feed",
    "https://alikonline.ir/category/diaspora/feed",
    "https://alikonline.ir/category/culture/feed",
    "https://alikonline.ir/category/community/feed",
    "https://alikonline.ir/category/economy/feed",
    "https://alikonline.ir/category/political/feed",
    "https://alikonline.ir/category/ideological/feed",
    "https://alikonline.ir/category/sport/feed",
    "https://alikonline.ir/category/social/feed",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["alikonline.ir"]
    allow = [
      "^/feed$",
      "^/comments/feed$",
      "^/category/diaspora/feed$",
      "^/category/culture/feed$",
      "^/category/community/feed$",
      "^/category/economy/feed$",
      "^/category/political/feed$",
      "^/category/ideological/feed$",
      "^/category/sport/feed$",
      "^/category/social/feed$",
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
    country  = "IR"
    city     = "Tehran"
    wikidata = "Q3616"
  }
}
