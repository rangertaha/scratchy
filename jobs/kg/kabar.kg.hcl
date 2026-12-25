job "kabar.kg" {
  enabled    = false
  schedule   = "5 10 * * *"
  domains    = ["kabar.kg"]
  start_urls = ["https://kabar.kg/", "https://kabar.kg/rss.xml"]

  rule {
    id            = "feeds"
    hosts         = ["kabar.kg"]
    allow         = ["^/rss\\.xml$"]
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
    country = "KG"
  }
}
