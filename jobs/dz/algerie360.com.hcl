job "algerie360.com" {
  enabled  = false
  schedule = "35 10 * * *"
  topics = [
    "competition discipline",
    "economy, business and finance",
    "motor car racing",
    "politics and government",
    "society",
    "sport",
  ]
  domains = ["www.algerie360.com"]
  start_urls = [
    "https://www.algerie360.com/",
    "https://www.algerie360.com/flux-rss-2-a-la-une",
    "https://www.algerie360.com/flux-atom-03-a-la-une",
    "https://www.algerie360.com/category/divertissement/feed/",
    "https://www.algerie360.com/category/automobile/feed/",
    "https://www.algerie360.com/category/algerie/feed/",
    "https://www.algerie360.com/category/sport/feed/",
    "https://www.algerie360.com/category/immobilier/feed/",
    "https://www.algerie360.com/category/international/feed/",
    "https://www.algerie360.com/category/diaspora/feed/",
    "https://www.algerie360.com/category/economie/feed/",
  ]

  rule {
    id    = "start"
    allow = ["^/$"]
  }

  rule {
    id    = "feeds"
    hosts = ["www.algerie360.com"]
    allow = [
      "^/flux\\-rss\\-2\\-a\\-la\\-une$",
      "^/flux\\-atom\\-03\\-a\\-la\\-une$",
      "^/category/divertissement/feed/$",
      "^/category/automobile/feed/$",
      "^/category/algerie/feed/$",
      "^/category/sport/feed/$",
      "^/category/immobilier/feed/$",
      "^/category/international/feed/$",
      "^/category/diaspora/feed/$",
      "^/category/economie/feed/$",
    ]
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
    country = "DZ"
  }
}
