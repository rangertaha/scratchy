job "elobservador.com.uy" {
  enabled  = false
  schedule = "12 21 * * *"
  domains  = ["www.elobservador.com.uy"]
  start_urls = [
    "https://www.elobservador.com.uy/",
    "https://www.elobservador.com.uy/argentina",
    "https://www.elobservador.com.uy/espana",
    "https://www.elobservador.com.uy/tag/venezuela",
    "https://www.elobservador.com.uy/tag/brasil",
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
    country  = "UY"
    city     = "Montevideo"
    wikidata = "Q1335"
  }
}
