job "apa.az" {
  enabled  = false
  schedule = "58 3 * * *"
  domains  = ["apa.az"]
  start_urls = [
    "https://apa.az/",
    "https://apa.az/rss",
    "https://apa.az/login",
    "https://apa.az/register",
    "https://apa.az/rates",
    "https://apa.az/politic",
    "https://apa.az/news",
    "https://apa.az/economy",
    "https://apa.az/politic/diaspora",
    "https://apa.az/news/social",
    "https://apa.az/news/incident",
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
    country = "AZ"
  }
}
