job "elbilad.net" {
  schedule = "26 6 * * *"
  domains  = ["www.elbilad.net"]
  start_urls = [
    "http://www.elbilad.net/",
    "https://www.elbilad.net/national",
    "https://www.elbilad.net/economique",
    "https://www.elbilad.net/sports",
    "https://www.elbilad.net/observateur",
    "https://www.elbilad.net/international",
    "https://www.elbilad.net/videos",
    "https://www.elbilad.net/chronique",
    "https://www.elbilad.net/actualites",
    "https://www.elbilad.net/tribunaux",
    "https://www.elbilad.net/local",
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
    country = "DZ"
  }
}
