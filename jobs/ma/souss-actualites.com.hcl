job "souss-actualites.com" {
  enabled  = false
  schedule = "2 3 * * *"
  domains  = ["souss-actualites.com"]
  start_urls = [
    "https://souss-actualites.com/",
    "https://souss-actualites.com/feed/",
    "https://souss-actualites.com/comments/feed/",
    "https://souss-actualites.com/category/economie/feed/",
    "https://souss-actualites.com/category/actualites/feed/",
    "https://souss-actualites.com/category/social/feed/",
    "https://souss-actualites.com/category/politique/feed/",
    "https://souss-actualites.com/category/international/feed/",
    "https://souss-actualites.com/category/culture/feed/",
    "https://souss-actualites.com/category/tourisme/feed/",
    "https://souss-actualites.com/category/sport/feed/",
    "https://souss-actualites.com/category/societe/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["souss-actualites.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/economie/feed/$",
      "^/category/actualites/feed/$",
      "^/category/social/feed/$",
      "^/category/politique/feed/$",
      "^/category/international/feed/$",
      "^/category/culture/feed/$",
      "^/category/tourisme/feed/$",
      "^/category/sport/feed/$",
      "^/category/societe/feed/$",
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
