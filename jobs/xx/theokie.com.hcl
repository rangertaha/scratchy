job "theokie.com" {
  domains    = ["theokie.com"]
  start_urls = ["https://www.theokie.com/"]

  rule {
    id            = "articles"
    allow         = ["^/[^/]+(-[^/-]+){4,}/?$"]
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
        value = "h1.cm-entry-title"
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.cm-entry-summary p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "article time.published"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = "article span.cm-author"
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
