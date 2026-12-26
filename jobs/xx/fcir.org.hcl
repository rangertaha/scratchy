job "fcir.org" {
  domains    = ["fcir.org"]
  start_urls = ["http://fcir.org/"]

  rule {
    id            = "articles"
    allow         = ["^/\\d{4}/\\d{2}/\\d{2}/[^/]+"]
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

    prop "title" {
      required = true
      selector {
        kind  = "css"
        value = "h1.entry-title"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "section.entry-content p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "article time"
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
