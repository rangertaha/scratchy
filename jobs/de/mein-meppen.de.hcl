job "mein-meppen.de" {
  domains    = ["mein-meppen.de"]
  start_urls = ["https://www.mein-meppen.de/"]

  rule {
    id            = "articles"
    allow         = ["^/aktuelles/c/\\d+/i/\\d+/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "links"
    content_types = ["html"]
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

  extractor "article" {
    extends = "article"

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "gb-detail-html div.texte p"
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "DE"
  }
}
