job "badil.info" {
  schedule = "47 11 * * *"
  domains  = ["badil.info"]
  start_urls = [
    "https://badil.info/",
    "https://badil.info/feed",
    "https://badil.info/comments/feed",
    "https://badil.info/category/sports/feed",
    "https://badil.info/category/economie/feed",
    "https://badil.info/category/badiltv/feed",
    "https://badil.info/category/opinion/feed",
    "https://badil.info/category/politique/feed",
    "https://badil.info/category/current/feed",
    "https://badil.info/category/info/feed",
    "https://badil.info/category/debats/feed",
  ]

  rule {
    id    = "feeds"
    hosts = ["badil.info"]
    allow = [
      "^/feed$",
      "^/comments/feed$",
      "^/category/sports/feed$",
      "^/category/economie/feed$",
      "^/category/badiltv/feed$",
      "^/category/opinion/feed$",
      "^/category/politique/feed$",
      "^/category/current/feed$",
      "^/category/info/feed$",
      "^/category/debats/feed$",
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
    country = "MA"
  }
}
