job "journaltahalil.com" {
  enabled  = false
  schedule = "34 12 * * *"
  domains  = ["www.journaltahalil.com"]
  start_urls = [
    "https://www.journaltahalil.com/",
    "https://www.journaltahalil.com/feed/",
    "https://www.journaltahalil.com/comments/feed/",
    "https://www.journaltahalil.com/category/actualites/feed/",
    "https://www.journaltahalil.com/category/politique/feed/",
    "https://www.journaltahalil.com/category/economie/feed/",
    "https://www.journaltahalil.com/category/sports/feed/",
    "https://www.journaltahalil.com/category/societe/feed/",
    "https://www.journaltahalil.com/category/culture/feed/",
    "https://www.journaltahalil.com/category/international/feed/",
    "https://www.journaltahalil.com/category/editorial/feed/",
    "https://www.journaltahalil.com/ar/feed/",
    "https://www.journaltahalil.com/ar/comments/feed/",
    "https://www.journaltahalil.com/category/securite/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.journaltahalil.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/actualites/feed/$",
      "^/category/politique/feed/$",
      "^/category/economie/feed/$",
      "^/category/sports/feed/$",
      "^/category/societe/feed/$",
      "^/category/culture/feed/$",
      "^/category/international/feed/$",
      "^/category/editorial/feed/$",
      "^/ar/feed/$",
      "^/ar/comments/feed/$",
      "^/category/securite/feed/$",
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
    country = "MR"
  }
}
