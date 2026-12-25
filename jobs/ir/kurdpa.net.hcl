job "kurdpa.net" {
  enabled  = false
  schedule = "39 11 * * *"
  domains  = ["kurdpa.net"]
  start_urls = [
    "https://kurdpa.net/",
    "https://kurdpa.net/feeds/ckb",
    "https://kurdpa.net/feeds/ku",
    "https://kurdpa.net/feeds/en",
    "https://kurdpa.net/feeds/fa",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["kurdpa.net"]
    allow         = ["^/feeds/ckb$", "^/feeds/ku$", "^/feeds/en$", "^/feeds/fa$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/news/[a-z0-9-]+/?$"]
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
    country = "IR"
  }
}
