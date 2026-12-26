job "bbc.com" {
  title    = "BBC"
  lang     = "en"
  enabled  = false
  schedule = "21 4 * * *"
  domains  = ["www.bbc.com"]
  start_urls = [
    "https://www.bbc.com/news",
    "https://www.bbc.com/news/world",
    "https://www.bbc.com/news/us-canada",
    "https://www.bbc.com/news/uk",
    "https://www.bbc.com/business",
    "https://www.bbc.com/innovation",
    "https://www.bbc.com/culture",
    "https://www.bbc.com/arts",
    "https://www.bbc.com/travel",
    "https://www.bbc.com/earth",
    "https://www.bbc.com/sport",
  ]

  rule {
    id            = "articles"
    allow         = ["^/(news|sport)(/[a-z0-9-]+)*/articles/c[a-z0-9]{9,}$", "^/[a-z-]+/article/\\d{8}-[a-z0-9-]+$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "sections"
    allow = [
      "^/(news|news/world|news/us-canada|news/uk|business|innovation|technology|culture|arts|travel|earth|future-planet|sport)$",
    ]
    content_types = ["html"]
  }

  extractor "article" {
    extends = "article"

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = "[data-testid^='byline-contributors-contributor'] span[class*='AuthorName']"
        then {
          kind  = "regex"
          value = "^\\s*(.*?)\\s*,?\\s*$"
        }
      }
      selector {
        kind  = "jsonld"
        value = "$[?(@.datePublished)].author[*].name"
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
