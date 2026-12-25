job "trtdeutsch.com" {
  enabled    = false
  schedule   = "48 22 * * *"
  topics     = ["crime, law and justice"]
  domains    = ["www.trtdeutsch.com"]
  start_urls = ["https://www.trtdeutsch.com/", "https://www.trtdeutsch.com/feed/rss.xml"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.trtdeutsch.com"]
    allow         = ["^/feed/rss\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/[a-z0-9-]+/?$"]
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
    country = "TR"
  }
}
