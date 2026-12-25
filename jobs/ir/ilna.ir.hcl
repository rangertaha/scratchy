job "ilna.ir" {
  enabled  = false
  schedule = "33 7 * * *"
  domains  = ["www.ilna.ir"]
  start_urls = [
    "http://www.ilna.ir/",
    "https://www.ilna.ir/en",
    "https://www.ilna.ir/ar",
    "https://www.ilna.ir/newsstudios/search",
    "https://www.ilna.ir/feeds/",
    "https://www.ilna.ir/links/categorized",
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
