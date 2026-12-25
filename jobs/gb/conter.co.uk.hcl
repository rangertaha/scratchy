job "conter.co.uk" {
  domains    = ["conter.scot"]
  start_urls = ["https://www.conter.scot/"]

  rule {
    id            = "articles"
    allow         = ["^/\\d{4}/\\d+/\\d+/[^/]+"]
    content_types = ["html"]
    extractor     = "article"
  }

  rule {
    id            = "links"
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team)/[^/?#]+/?$",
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
        value = "div.entry-content-body p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "article time.mono"
        then {
          kind  = "regex"
          value = "\\d{2}\\.\\d{2}\\.\\d{4}"
        }
        transform "date" {
          format = "%d.%m.%Y"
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

  place {
    country = "GB"
  }
}
