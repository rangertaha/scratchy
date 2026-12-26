job "una-oic.org" {
  enabled  = false
  schedule = "54 6 * * *"
  domains  = ["una-oic.org"]
  start_urls = [
    "https://una-oic.org/",
    "https://una-oic.org/feed/",
    "https://una-oic.org/comments/feed/",
    "https://una-oic.org/category/palestinian/feed/",
    "https://una-oic.org/category/economy/feed/",
    "https://una-oic.org/category/embassies/feed/",
    "https://una-oic.org/category/all/feed/",
    "https://una-oic.org/category/technology/feed/",
    "https://una-oic.org/category/travel/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["una-oic.org"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/category/palestinian/feed/$",
      "^/category/economy/feed/$",
      "^/category/embassies/feed/$",
      "^/category/all/feed/$",
      "^/category/technology/feed/$",
      "^/category/travel/feed/$",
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
    country = "SA"
  }
}
