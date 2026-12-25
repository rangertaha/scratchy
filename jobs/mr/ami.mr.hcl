job "ami.mr" {
  enabled    = false
  schedule   = "18 9 * * *"
  domains    = ["www.ami.mr"]
  start_urls = ["http://www.ami.mr/", "https://www.ami.mr/feed", "https://www.ami.mr/comments/feed"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.ami.mr"]
    allow         = ["^/feed$", "^/comments/feed$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/archives/\\d+/?$"]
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
