job "icana.ir" {
  enabled  = false
  schedule = "34 21 * * *"
  domains  = ["www.icana.ir"]
  start_urls = [
    "http://www.icana.ir/",
    "https://www.icana.ir/archive",
    "https://www.icana.ir/service/social",
    "https://www.icana.ir/service/economic",
    "https://www.icana.ir/service/political",
    "https://www.icana.ir/service/cultural",
    "https://www.icana.ir/service/provinces",
    "https://www.icana.ir/service/photo",
    "https://www.icana.ir/service/video",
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
    country = "IR"
  }
}
