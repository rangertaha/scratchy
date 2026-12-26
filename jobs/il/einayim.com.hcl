job "einayim.com" {
  schedule = "44 14 * * *"
  domains  = ["www.einayim.com"]
  start_urls = [
    "https://www.einayim.com/",
    "https://www.einayim.com/feed/",
    "https://www.einayim.com/comments/feed/",
    "https://www.einayim.com/category/blog/feed/",
    "https://www.einayim.com/shop/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.einayim.com"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/category/blog/feed/$", "^/shop/feed/$"]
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
    country = "IL"
  }
}
