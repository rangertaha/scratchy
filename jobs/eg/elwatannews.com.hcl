job "elwatannews.com" {
  enabled  = false
  schedule = "3 6 * * *"
  domains  = ["www.elwatannews.com"]
  start_urls = [
    "https://www.elwatannews.com/",
    "https://www.elwatannews.com/user/login",
    "https://www.elwatannews.com/ads",
    "https://www.elwatannews.com/articles",
    "https://www.elwatannews.com/albums",
    "https://www.elwatannews.com/aboutus",
    "https://www.elwatannews.com/terms/",
    "https://www.elwatannews.com/privacy",
    "https://www.elwatannews.com/mangers",
    "https://www.elwatannews.com/editorial",
    "https://www.elwatannews.com/protocol",
  ]

  rule {
    id = "start"
    allow = [
      "^/$",
      "^/aboutus$",
      "^/ads$",
      "^/albums$",
      "^/articles$",
      "^/editorial$",
      "^/mangers$",
      "^/privacy$",
      "^/protocol$",
      "^/terms/$",
      "^/user/login$",
    ]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/\\d+/?$"]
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
    country = "EG"
  }
}
