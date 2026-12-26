job "openlynews.com" {
  domains    = ["openlynews.com"]
  start_urls = ["https://www.openlynews.com/"]

  rule {
    id            = "articles"
    allow         = ["^/i/\\?id=[0-9a-f-]+"]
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
        value = "h1"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.body-text p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div.meta"
        then {
          kind  = "regex"
          value = "\\d{1,2} \\w+ \\d{4}"
        }
        transform "date" {
          format = "%d %B %Y"
        }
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
