job "borna.news" {
  enabled  = false
  schedule = "57 18 * * *"
  domains  = ["borna.news"]
  start_urls = [
    "https://borna.news/",
    "https://borna.news/fa/rss/allnews",
    "https://borna.news/ar/rss/allnews",
    "https://borna.news/en/rss/allnews",
  ]

  rule {
    id            = "feeds"
    hosts         = ["borna.news"]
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
