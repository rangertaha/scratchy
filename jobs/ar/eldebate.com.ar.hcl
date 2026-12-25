job "eldebate.com.ar" {
  title       = "El Debate"
  description = "El Debate, from Wikidata Q113995871"
  lang        = "es"
  enabled     = false
  domains     = ["eldebate.com.ar"]
  start_urls  = ["https://www.eldebate.com.ar/"]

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
    country  = "AR"
    city     = "Zárate"
    wikidata = "Q246956"
  }
}
