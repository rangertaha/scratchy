job "tunisienumerique.com" {
  enabled  = false
  schedule = "23 13 * * *"
  domains  = ["www.tunisienumerique.com"]
  start_urls = [
    "https://www.tunisienumerique.com/",
    "https://www.tunisienumerique.com/feed/",
    "https://www.tunisienumerique.com/feed/atom/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.tunisienumerique.com"]
    allow         = ["^/feed/$", "^/feed/atom/$"]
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
    country = "TN"
  }
}
