job "propublica.org" {
  title      = "ProPublica"
  lang       = "en"
  domains    = ["propublica.org"]
  start_urls = ["https://www.propublica.org/"]

  rule {
    id = "articles"
    deny = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractor     = "article"
  }

  rule {
    id = "profile"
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

  extractor "person" {
    extends = "person"

    prop "name" {
      selector {
        kind     = "css"
        value    = "h1.people-listing-header__hed"
        priority = 10

        transform "trim" {
        }
      }
    }

    prop "job_title" {
      selector {
        kind     = "css"
        value    = ".people-listing-header__bio-short"
        priority = 10

        transform "trim" {
        }
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = ".people-listing-bio"
        priority = 10

        transform "sanitize" {
        }
      }
    }

    prop "image" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:image']@content"
        priority = 10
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
