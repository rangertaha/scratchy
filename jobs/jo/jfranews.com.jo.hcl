job "jfranews.com.jo" {
  enabled  = false
  schedule = "3 7 * * *"
  topics = [
    "arts and entertainment",
    "arts, culture, entertainment and media",
    "design (visual arts)",
    "visual arts",
  ]
  domains    = ["jfranews.com.jo"]
  start_urls = ["https://jfranews.com.jo/", "https://jfranews.com.jo/home"]

  rule {
    id    = "start"
    allow = ["^/$", "^/home$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/article/\\d+/?$"]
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
    country = "JO"
  }
}
