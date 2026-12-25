job "winwin.com" {
  enabled  = false
  schedule = "13 2 * * *"
  domains  = ["www.winwin.com"]
  start_urls = [
    "https://www.winwin.com/",
    "https://www.winwin.com/news/homepage",
    "https://www.winwin.com/videos/homepage",
    "https://www.winwin.com/media",
    "https://www.winwin.com/career",
  ]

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
    country = "QA"
  }
}
