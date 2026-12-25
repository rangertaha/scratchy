job "lavozdeasturias.es" {
  title       = "La Voz de Asturias"
  description = "La Voz de Asturias, from Wikidata Q2472456"
  lang        = "es"
  enabled     = false
  domains     = ["lavozdeasturias.es"]
  start_urls  = ["https://www.lavozdeasturias.es/"]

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
    country  = "ES"
    city     = "Oviedo"
    wikidata = "Q14317"
  }
}
