job "lavieeco.com" {
  enabled  = false
  schedule = "26 5 * * *"
  domains  = ["www.lavieeco.com"]
  start_urls = [
    "http://www.lavieeco.com/",
    "https://www.lavieeco.com/feed/",
    "https://www.lavieeco.com/comments/feed/",
    "https://www.lavieeco.com/pouvoirs/feed/",
    "https://www.lavieeco.com/pouvoirs/partis/feed/",
    "https://www.lavieeco.com/pouvoirs/territoires/feed/",
    "https://www.lavieeco.com/pouvoirs/securite/feed/",
    "https://www.lavieeco.com/argent/feed/",
    "https://www.lavieeco.com/argent/epargne/feed/",
    "https://www.lavieeco.com/argent/taux/feed/",
    "https://www.lavieeco.com/argent/banques/feed/",
    "https://www.lavieeco.com/argent/budget/feed/",
    "https://www.lavieeco.com/argent/public/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["www.lavieeco.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/pouvoirs/feed/$",
      "^/pouvoirs/partis/feed/$",
      "^/pouvoirs/territoires/feed/$",
      "^/pouvoirs/securite/feed/$",
      "^/argent/feed/$",
      "^/argent/epargne/feed/$",
      "^/argent/taux/feed/$",
      "^/argent/banques/feed/$",
      "^/argent/budget/feed/$",
      "^/argent/public/feed/$",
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
