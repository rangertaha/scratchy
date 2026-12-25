job "lecalame.info" {
  enabled  = false
  schedule = "3 10 * * *"
  topics = [
    "business enterprise",
    "commercial fishing",
    "economy, business and finance",
    "fishing",
    "leisure",
    "lifestyle and leisure",
    "outdoor recreational activities",
    "products and services",
  ]
  domains    = ["www.lecalame.info", "lecalame.info"]
  start_urls = ["https://www.lecalame.info/", "https://lecalame.info/?q=rss.xml"]

  rule {
    id            = "feeds"
    hosts         = ["lecalame.info"]
    allow         = ["^/\\?q=rss\\.xml$"]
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
    country = "MR"
  }
}
