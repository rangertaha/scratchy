job "npr.org" {
  title      = "NPR"
  lang       = "en"
  priority   = 10
  domains    = ["npr.org"]
  start_urls = [
    "https://npr.org/",
    "https://feeds.npr.org/1002/rss.xml",
    "https://feeds.npr.org/1001/rss.xml",
    "https://feeds.npr.org/1039/rss.xml",
  ]

  rule {
    id = "articles"
    deny = [
      "^/people/\\d+/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/people/\\d+/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  rule {
    id            = "feeds"
    allow         = ["^/1002/rss\\.xml$", "^/1001/rss\\.xml$", "^/1039/rss\\.xml$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "type" {
      required = true
    }
  }

  extractor "person" {
    extends = "person"

    prop "name" {
      selector {
        kind     = "css"
        value    = ".storytitle h1"
        priority = 10

        transform "trim" {
        }
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 10
      }
    }

    prop "image" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:image']@content"
        priority = 10
      }
    }

    prop "job_title" {
      selector {
        kind     = "css"
        value    = ".storytitle h2.contentsubtitle"
        priority = 10

        transform "trim" {
        }
      }
    }
  }

  settings {
    page_limit  = 40
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }

  place {
    country = "US"
  }
}
