job "almodon.com" {
  enabled  = false
  schedule = "58 16 * * *"
  domains  = ["www.almodon.com"]
  start_urls = [
    "https://www.almodon.com/portal",
    "https://www.almodon.com/politics",
    "https://www.almodon.com/economy",
    "https://www.almodon.com/arabworld",
    "https://www.almodon.com/society",
    "https://www.almodon.com/opinion",
    "https://www.almodon.com/culture",
    "https://www.almodon.com/media",
    "https://www.almodon.com/video",
    "https://www.almodon.com/infograph",
    "https://www.almodon.com/blogs",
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
    country  = "LB"
    city     = "Beirut"
    wikidata = "Q3820"
  }
}
