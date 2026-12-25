job "litvestnik.com" {
  enabled  = false
  schedule = "34 15 * * *"
  topics   = ["arts and entertainment", "arts, culture, entertainment and media", "music", "musical genre"]
  domains  = ["litvestnik.com"]
  start_urls = [
    "https://litvestnik.com/",
    "https://litvestnik.com/feed/",
    "https://litvestnik.com/comments/feed/",
    "https://litvestnik.com/homepage/feed/",
    "https://litvestnik.com/author/mayseag/feed/",
    "https://litvestnik.com/category/abroad/feed/",
  ]

  rule {
    id    = "feeds"
    hosts = ["litvestnik.com"]
    allow = [
      "^/feed/$",
      "^/comments/feed/$",
      "^/homepage/feed/$",
      "^/author/mayseag/feed/$",
      "^/category/abroad/feed/$",
    ]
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
    country  = "BG"
    city     = "Sofia"
    wikidata = "Q472"
  }
}
