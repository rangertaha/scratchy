job "golfegroupe.com" {
  enabled    = false
  schedule   = "3 3 * * *"
  domains    = ["golfegroupe.com"]
  start_urls = ["https://golfegroupe.com/"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "articles"
    allow         = ["^/porno\\-video/\\d+/?$"]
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
    country  = "BJ"
    city     = "Cotonou"
    wikidata = "Q43595"
  }
}
