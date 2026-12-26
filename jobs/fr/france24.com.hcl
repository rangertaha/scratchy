job "france24.com" {
  title      = "FRANCE 24"
  lang       = "fr"
  domains    = ["france24.com"]
  start_urls = ["https://www.france24.com/", "https://www.france24.com/en/rss"]

  rule {
    id = "articles"
    deny = [
      "^/[a-z]{2}/(author|auteur|autor)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "profile"
    allow = [
      "^/[a-z]{2}/(author|auteur|autor)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  rule {
    id            = "feeds"
    allow         = ["^/en/rss$"]
    content_types = ["xml"]
  }

  # Any page is read, so only what states that it is an article is kept.
  extractor "article" {
    extends = "article"

    prop "body" {
      type = "list(string)"

      selector {
        kind     = "css"
        value    = ".t-content__body p"
        priority = 10

        transform "trim" {
        }
      }
    }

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
    country = "FR"
  }
}
