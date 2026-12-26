job "daraj.media" {
  schedule = "33 11 * * *"
  domains  = ["daraj.media"]
  start_urls = [
    "https://daraj.media/",
    "https://daraj.media/feed/",
    "https://daraj.media/comments/feed/",
    "https://daraj.media/caricature/feed/",
    "https://daraj.media/en/feed/",
    "https://daraj.media/en/comments/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["daraj.media"]
    allow         = ["^/feed/$", "^/comments/feed/$", "^/caricature/feed/$", "^/en/feed/$", "^/en/comments/feed/$"]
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
    country = "LB"
  }
}
