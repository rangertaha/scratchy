job "weiwuhui.com" {
  domains    = ["weiwuhui.com"]
  start_urls = ["http://weiwuhui.com/"]

  rule {
    id            = "articles"
    allow         = ["^/\\d+\\.html$"]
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
        value = "div.entry-content p, div.entry-content section"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "time.published"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = "span.byline"
        then {
          kind  = "regex"
          value = "Author (.*)"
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
