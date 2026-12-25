job "srugim.co.il" {
  enabled  = false
  schedule = "29 15 * * *"
  domains  = ["www.srugim.co.il"]
  start_urls = [
    "http://www.srugim.co.il/",
    "https://www.srugim.co.il/feed",
    "https://www.srugim.co.il/newsflash/feed",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.srugim.co.il"]
    allow         = ["^/feed$", "^/newsflash/feed$"]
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
    country = "IL"
  }
}
