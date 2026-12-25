# Articles with their bylines, from ProPublica.
job "dev-articles" {
  title      = "Articles for development"
  lang       = "en"
  domains    = ["www.propublica.org"]
  start_urls = ["https://www.propublica.org/"]

  rule {
    id            = "start"
    allow         = ["^/$"]
    content_types = ["html"]
  }

  rule {
    id            = "articles"
    follow        = false
    allow         = ["^/article/[^/?#]+/?$"]
    content_types = ["html"]
    extractor     = "story"
  }

  extractor "story" {
    item_type = "article"
    extends   = "article"
    selector {
      prop     = "title"
      kind     = "css"
      value    = "h1.entry-title"
      priority = 5
    }

    selector {
      prop     = "authors"
      kind     = "attr"
      value    = "meta[name='author']@content"
      priority = 5
      transform "replace" {
        pattern = ",? and "
        with    = ", "
      }
      transform "split" {
        on = ", "
      }
    }

    selector {
      prop  = "topics"
      kind  = "css"
      value = ".taxonomy-pp_topic a[rel=tag]"
      transform "sanitize" {}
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
