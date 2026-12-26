job "alwatan.sy" {
  enabled  = false
  schedule = "4 11 * * *"
  domains  = ["alwatan.sy"]
  start_urls = [
    "http://alwatan.sy/",
    "https://alwatan.sy/feed/",
    "https://alwatan.sy/comments/feed/",
    "https://alwatan.sy/programs/feed/",
    "https://alwatan.sy/category/newspaper/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["alwatan.sy"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/programs/feed/$", "^/category/newspaper/feed/$"]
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
    country = "SY"
  }
}
