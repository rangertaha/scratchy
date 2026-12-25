job "akhbarelyom.com" {
  enabled  = false
  schedule = "42 18 * * *"
  topics   = ["election", "politics and government"]
  domains  = ["akhbarelyom.com"]
  start_urls = [
    "https://akhbarelyom.com/",
    "https://akhbarelyom.com/pdf",
    "https://akhbarelyom.com/akhbar",
    "https://akhbarelyom.com/akhbarelyom",
    "https://akhbarelyom.com/akhersaa",
    "https://akhbarelyom.com/hawadeth",
    "https://akhbarelyom.com/adab",
    "https://akhbarelyom.com/nogoom",
    "https://akhbarelyom.com/riadah",
    "https://akhbarelyom.com/sayarat",
    "https://akhbarelyom.com/allwaa",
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
    country = "EG"
  }
}
