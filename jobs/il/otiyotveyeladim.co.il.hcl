job "otiyotveyeladim.co.il" {
  enabled  = false
  schedule = "18 2 * * *"
  domains  = ["otiyotveyeladim.co.il"]
  start_urls = [
    "https://otiyotveyeladim.co.il/",
    "https://otiyotveyeladim.co.il/feed/",
    "https://otiyotveyeladim.co.il/comments/feed/",
  ]

  rule {
    id            = "feeds"
    hosts         = ["otiyotveyeladim.co.il"]
    allow         = ["^/feed/$", "^/comments/feed/$"]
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
