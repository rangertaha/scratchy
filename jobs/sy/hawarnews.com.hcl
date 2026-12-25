job "hawarnews.com" {
  enabled  = false
  schedule = "27 19 * * *"
  domains  = ["hawarnews.com"]
  start_urls = [
    "https://hawarnews.com/",
    "https://hawarnews.com/ar/",
    "https://hawarnews.com/ar",
    "https://hawarnews.com/kr",
    "https://hawarnews.com/en",
    "https://hawarnews.com/es",
    "https://hawarnews.com/ru",
    "https://hawarnews.com/ar/arsiv",
    "https://hawarnews.com/ar/about",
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
    country = "SY"
  }
}
