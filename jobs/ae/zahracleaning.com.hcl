job "zahracleaning.com" {
  enabled  = false
  schedule = "52 23 * * *"
  domains  = ["zahracleaning.com"]
  start_urls = [
    "https://zahracleaning.com/",
    "https://zahracleaning.com/feed/",
    "https://zahracleaning.com/comments/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["zahracleaning.com"]
    allow         = ["^/feed/$", "^/comments/feed/$"]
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
    country = "AE"
  }
}
