job "aljoumhouria.com" {
  enabled  = false
  schedule = "5 16 * * *"
  domains  = ["www.aljoumhouria.com"]
  start_urls = [
    "http://www.aljoumhouria.com/",
    "https://www.aljoumhouria.com/issues",
    "https://www.aljoumhouria.com/ar",
    "https://www.aljoumhouria.com/login",
    "https://www.aljoumhouria.com/register",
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
