job "lehtiluukku.fi" {
  title       = "Saariselän Sanomat"
  description = "Saariselän Sanomat, from Wikidata Q18680206"
  lang        = "fi"
  enabled     = false
  domains     = ["lehtiluukku.fi"]
  start_urls  = ["http://www.lehtiluukku.fi/pub?id=20206"]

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
    country  = "FI"
    city     = "Saariselkä"
    wikidata = "Q103976114"
  }
}
