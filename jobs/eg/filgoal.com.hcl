job "filgoal.com" {
  enabled  = false
  schedule = "30 20 * * *"
  topics   = ["politics and government"]
  domains  = ["www.filgoal.com"]
  start_urls = [
    "https://www.filgoal.com/",
    "https://www.filgoal.com/articles",
    "https://www.filgoal.com/matches",
    "https://www.filgoal.com/videos",
    "https://www.filgoal.com/albums",
    "https://www.filgoal.com/authors",
    "https://www.filgoal.com/games",
    "https://www.filgoal.com/championships",
    "https://www.filgoal.com/search/filter",
  ]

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
    country = "EG"
  }
}
