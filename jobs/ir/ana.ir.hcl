job "ana.ir" {
  enabled  = false
  schedule = "22 1 * * *"
  topics   = ["science and technology"]
  domains  = ["ana.ir"]
  start_urls = [
    "https://ana.ir/",
    "https://ana.ir/fa/rss/allnews",
    "https://ana.ir/ar/rss/allnews",
    "https://ana.ir/en/rss/allnews",
  ]

  rule {
    id            = "feeds"
    hosts         = ["ana.ir"]
    allow         = ["^/fa/rss/allnews$", "^/ar/rss/allnews$", "^/en/rss/allnews$"]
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
