job "hespress.com" {
  enabled  = false
  schedule = "14 2 * * *"
  domains  = ["www.hespress.com"]
  start_urls = [
    "https://www.hespress.com/",
    "https://www.hespress.com/politique",
    "https://www.hespress.com/regions",
    "https://www.hespress.com/societe",
    "https://www.hespress.com/economie",
    "https://www.hespress.com/medias",
    "https://www.hespress.com/tamazight",
    "https://www.hespress.com/sport",
    "https://www.hespress.com/international",
    "https://www.hespress.com/all",
    "https://www.hespress.com/tag/headlines",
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
    country = "MA"
  }
}
