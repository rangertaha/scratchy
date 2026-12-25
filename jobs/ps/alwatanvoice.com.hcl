job "alwatanvoice.com" {
  enabled    = false
  schedule   = "36 9 * * *"
  domains    = ["www.alwatanvoice.com"]
  start_urls = ["https://www.alwatanvoice.com/arabic/index.html", "https://www.alwatanvoice.com/feeds/"]

  rule {
    id            = "feeds"
    hosts         = ["www.alwatanvoice.com"]
    allow         = ["^/feeds/$"]
    content_types = ["xml"]
  }

  rule {
    id    = "articles"
    allow = ["^/"]
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractor     = "article"
  }

  rule {
    id = "authors"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "PS"
  }
}
