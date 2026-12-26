job "theguardian.com" {
  title      = "The Guardian"
  lang       = "en"
  enabled    = false
  schedule   = "33 15 * * *"
  domains    = ["www.theguardian.com"]
  start_urls = ["https://www.theguardian.com/uk-news/rss", "https://www.theguardian.com/world/rss"]

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+(/[a-z0-9-]+)?/\\d{4}/[a-z]{3}/\\d{2}/[a-z0-9-]+$"]
    deny          = ["/live/", "/gallery/", "/video/", "/audio/", "/picture/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "feeds"
    allow         = ["^/[a-z0-9-]+(/[a-z0-9-]+)?/rss$"]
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
        value    = "[data-gu-name='headline'] h1, h1"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@.datePublished)].headline"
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
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = ".article-body-commercial-selector > p, .article-body-commercial-selector [data-spacefinder-role='nested'] > p"
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$[?(@.datePublished)].author[*].name"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "[data-gu-name='byline'] a[rel='author']"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@.datePublished)].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@.dateModified)].dateModified"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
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
