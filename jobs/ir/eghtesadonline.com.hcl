job "eghtesadonline.com" {
  schedule = "3 10 * * *"
  domains  = ["www.eghtesadonline.com"]
  start_urls = [
    "http://www.eghtesadonline.com/",
    "https://www.eghtesadonline.com/fa/updates/allnews",
    "https://www.eghtesadonline.com/en/updates/allnews",
  ]

  rule {
    id            = "feeds"
    hosts         = ["www.eghtesadonline.com"]
    allow         = ["^/fa/updates/allnews$", "^/en/updates/allnews$"]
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
    country = "IR"
  }
}
