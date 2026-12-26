job "assabah.ma" {
  schedule = "10 20 * * *"
  domains  = ["assabah.ma"]
  start_urls = [
    "https://assabah.ma/",
    "https://assabah.ma/feed",
    "https://assabah.ma/comments/feed",
    "https://assabah.ma/category/communique/feed",
    "https://assabah.ma/abonnement/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["assabah.ma"]
    allow         = ["^/feed$", "^/comments/feed$", "^/category/communique/feed$", "^/abonnement/feed/$"]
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
