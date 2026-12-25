# Journalists and other authors, from ProPublica's staff pages.
job "dev-profiles" {
  title      = "Author profiles for development"
  lang       = "en"
  domains    = ["www.propublica.org"]
  start_urls = ["https://www.propublica.org/people"]

  rule {
    id            = "start"
    allow         = ["^/people/?$"]
    content_types = ["html"]
  }

  rule {
    id            = "profile"
    allow         = ["^/people/[^/?#]+/?$"]
    content_types = ["html"]
    follow        = false
    extractor     = "journalist"
  }

  # The page has no JSON-LD about the person, so the markup has to do.
  extractor "journalist" {
    item_type = "profile"
    extends   = "person"
    selector {
      prop  = "url"
      kind  = "attr"
      value = "link[rel=canonical]@href"
    }

    selector {
      prop  = "name"
      kind  = "css"
      value = "h1.people-listing-header__hed"
    }

    selector {
      prop     = "description"
      kind     = "css"
      value    = ".people-listing-bio"
      priority = 6
      transform "sanitize" {}
    }

    selector {
      prop     = "description"
      kind     = "css"
      value    = ".people-listing-header__bio-short"
      priority = 5
      transform "sanitize" {}
    }

    selector {
      prop  = "affiliation"
      kind  = "attr"
      value = "meta[property='og:site_name']@content"
    }

    selector {
      prop  = "image"
      kind  = "attr"
      value = "figure.wp-block-post-featured-image img[src*='/uploads/']@src"
      transform "replace" {
        pattern = "\\?.*$"
        with    = ""
      }
    }

    selector {
      prop  = "same_as"
      kind  = "attr"
      value = ".wp-block-propublica-profile-social-links a@href"
    }

    prop "stories" {
      records {
        root {
          selector {
            kind  = "css"
            value = ".people-listing-stories .story-card__hed a"
          }
        }

        prop "title" {
          required = true
          selector {
            kind  = "xpath"
            value = "."
            transform "sanitize" {}
          }
        }

        prop "url" {
          selector {
            kind  = "attr"
            value = "href"
            transform "clean_url" {}
          }
        }
      }
    }
  }

  settings {
    page_limit  = 15
    depth_limit = 1
    delay       = "2s"
    per_host    = 1
    learn       = false
  }
}
