job "esp.md" {
  enabled  = false
  schedule = "34 14 * * *"
  domains  = ["esp.md"]
  start_urls = [
    "https://esp.md/ro",
    "https://esp.md/ro/sobytiya",
    "https://esp.md/ro/podrobnosti",
    "https://esp.md/ro/interaktiv",
    "https://esp.md/ro/kaleydoskop",
    "https://esp.md/ru/catalog",
    "https://esp.md/ru/sp",
    "https://esp.md/ru",
    "http://esp.md/sobytiya",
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
    country  = "MD"
    city     = "Bălți"
    wikidata = "Q37801"
  }
}
