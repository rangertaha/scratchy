job "dw.com" {
  title      = "DW"
  lang       = "de"
  domains    = ["dw.com"]
  start_urls = ["https://www.dw.com/de/themen/s-9077"]

  # Section fronts have only links.
  rule {
    id            = "sections"
    allow         = ["^/[a-z]{2}/[^/?#]+/s-\\d+$"]
    content_types = ["html"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z]{2}/[^/?#]+/a-\\d+$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/[a-z]{2}/[^/?#]+/person-\\d+$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  extractor "person" {
    extends = "person"

    prop "name" {
      selector {
        kind     = "css"
        value    = "h1"
        priority = 10

        transform "trim" {
        }
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 10
      }
    }

    prop "image" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:image']@content"
        priority = 10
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
