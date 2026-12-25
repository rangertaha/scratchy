job "scripting.com" {
  title      = "Scripting News"
  lang       = "en"
  domains    = ["scripting.com"]
  start_urls = ["http://scripting.com/"]

  rule {
    id            = "articles"
    allow         = ["^/(scripting/)?\\d{4}/\\d{2}/\\d{2}/\\w+\\.html"]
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
        value = "title"
        then {
          kind  = "regex"
          value = "^(?:Scripting News: )?(.*)"
        }
      }
    }

    prop "body" {
      type     = "list(string)"
      required = true
      selector {
        kind  = "css"
        value = "div.divPostBody p, div.divTitledItem li, div.divTitledItem p"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind  = "css"
        value = "div.divPostTime, div.divStoryPagePostTime"
        then {
          kind  = "regex"
          value = "\\w+ \\d+, \\d{4}"
        }
        transform "date" {
          format = "%B %d, %Y"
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
