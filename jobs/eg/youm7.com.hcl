job "youm7.com" {
  enabled  = false
  schedule = "27 14 * * *"
  domains  = ["www.youm7.com"]
  start_urls = [
    "https://www.youm7.com/",
    "https://www.youm7.com/home/advert",
    "https://www.youm7.com/home/index",
    "https://www.youm7.com/videos",
    "https://www.youm7.com/Editor/Alleditors",
    "https://www.youm7.com/rss/rss",
    "https://www.youm7.com/Tags/Index",
    "https://www.youm7.com/AboutUs",
    "https://www.youm7.com/privacy",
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
    country = "EG"
  }
}
