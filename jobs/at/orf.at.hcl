job "orf.at" {
  title      = "ORF.at"
  lang       = "de"
  enabled    = false
  schedule   = "48 16 * * *"
  domains    = ["rss.orf.at", "orf.at"]
  start_urls = ["https://rss.orf.at/news.xml"]

  rule {
    id            = "articles"
    hosts         = ["orf.at"]
    allow         = ["^/stories/\\d+/$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "feeds"
    hosts         = ["rss.orf.at"]
    allow         = ["^/news\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1.story-lead-headline"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "css"
        value    = ".story-lead-text"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = ".story-story > p"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = ".story-story > p"
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".story-footer .byline p"
        priority = 2
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author..name"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "css"
        value    = ".story-meta-dates .print-only"
        priority = 1
        transform "trim" {
        }
        transform "date" {
          format   = "%d.%m.%Y %H.%M"
          timezone = "+01:00"
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind  = "jsonld"
        value = "$[?(@['@type']=='NewsArticle')].dateModified"
        transform "date" {
        }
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
