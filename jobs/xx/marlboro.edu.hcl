job "marlboro.edu" {
  title      = "Marlboro College News"
  domains    = ["marlboro.emerson.edu"]
  start_urls = ["https://marlboro.emerson.edu/"]

  rule {
    id            = "articles"
    allow         = ["^/[^/]+(-[^/-]+){3,}/?$"]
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
        value = "div.entry-content p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "span.posted-on time.published"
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
