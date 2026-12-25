job "dmag.co.il" {
  schedule   = "39 2 * * *"
  domains    = ["www.dmag.co.il"]
  start_urls = ["https://www.dmag.co.il/pub/shvii"]

  rule {
    id    = "start"
    allow = ["^/pub/shvii$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/pub/shvii/[a-z0-9-]+/index\\.html/?$"]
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
    country = "IL"
  }
}
