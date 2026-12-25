job "examiner.media" {
  enabled    = false
  schedule   = "1 0 * * *"
  topics     = ["crime, law and justice"]
  domains    = ["www.examiner.media"]
  start_urls = ["https://www.examiner.media/", "https://www.examiner.media/rss/"]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id            = "feeds"
    hosts         = ["www.examiner.media"]
    allow         = ["^/rss/$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/?$"]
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
    country  = "LK"
    city     = "Colombo"
    wikidata = "Q35381"
  }
}
