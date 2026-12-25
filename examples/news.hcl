# Read articles found through a site's feeds. Structured data comes first and
# the page's own markup is the fallback.
job "news" {
  domains    = ["news.example"]
  start_urls = ["https://news.example/rss.xml"]

  rule {
    id            = "feeds"
    content_types = ["application/rss+xml", "application/atom+xml", "text/xml"]
    allow         = ["\\.xml$"]
  }

  rule {
    id        = "articles"
    allow     = ["^/news/\\d+"]
    follow    = false
    extractor = "article"
  }

  extractor "article" {
    prop "title" {
      required = true
      selector {
        kind     = "jsonld"
        value    = "$[?@['@type']=='NewsArticle'].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
      selector {
        kind  = "css"
        value = "h1"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?@['@type']=='NewsArticle'].datePublished"
        priority = 1
      }
      selector {
        kind  = "attr"
        value = "time@datetime"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = ".byline"
        transform "replace" {
          pattern = "^By\\s+"
        }
        transform "replace" {
          pattern = "\\s+and\\s+"
          with    = ","
        }
        transform "split" {
          on = ","
        }
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = "article p"
      }
    }
  }
}
