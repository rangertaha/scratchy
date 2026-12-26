job "dia-algerie.com" {
  schedule = "9 8 * * *"
  domains  = ["dia-algerie.com"]
  start_urls = [
    "https://dia-algerie.com/",
    "https://dia-algerie.com/feed/",
    "https://dia-algerie.com/comments/feed/",
    "https://dia-algerie.com/dia-3/feed/",
    "https://dia-algerie.com/actualite/feed/",
    "https://dia-algerie.com/actualite/cinema/feed/",
    "https://dia-algerie.com/actualite/publicite/feed/",
    "https://dia-algerie.com/actualite/telecom/feed/",
    "https://dia-algerie.com/communique/feed/",
    "https://dia-algerie.com/confidentiel/feed/",
    "https://dia-algerie.com/culture/feed/",
    "https://dia-algerie.com/interview/feed/",
    "https://dia-algerie.com/media/feed/",
    "https://dia-algerie.com/culture/television/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["dia-algerie.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/dia\\-3/feed/$",
      "^/actualite/feed/$",
      "^/actualite/cinema/feed/$",
      "^/actualite/publicite/feed/$",
      "^/actualite/telecom/feed/$",
      "^/communique/feed/$",
      "^/confidentiel/feed/$",
      "^/culture/feed/$",
      "^/interview/feed/$",
      "^/media/feed/$",
      "^/culture/television/feed/$",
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
    country = "DZ"
  }
}
