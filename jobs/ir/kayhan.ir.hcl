job "kayhan.ir" {
  enabled  = false
  schedule = "8 7 * * *"
  domains  = ["kayhan.ir"]
  start_urls = [
    "http://kayhan.ir/",
    "https://kayhan.ir/fa/rss/allnews",
    "https://kayhan.ir/ar/rss/allnews",
    "https://kayhan.ir/en/rss/allnews",
  ]

  rule {
    id            = "feeds"
    hosts         = ["kayhan.ir"]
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
