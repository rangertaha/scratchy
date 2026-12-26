job "adolescent.net" {
  domains    = ["adolescent.net"]
  start_urls = ["https://www.adolescent.net/"]

  rule {
    id            = "articles"
    allow         = ["^/a/[^/]+"]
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
        value = "div#body-refresh p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div#post-date-refresh"
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
