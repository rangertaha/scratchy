job "reviewjournal.com" {
  title       = "Las Vegas Review-Journal"
  description = "Las Vegas Review-Journal, from Wikidata Q3632498"
  lang        = "en"
  enabled     = false
  domains     = ["reviewjournal.com"]
  start_urls  = ["http://www.reviewjournal.com/"]

  rule {
    id = "articles"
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

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country  = "US"
    city     = "Las Vegas"
    wikidata = "Q23768"
  }
}
