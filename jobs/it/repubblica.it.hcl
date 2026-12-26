job "repubblica.it" {
  title    = "la Repubblica"
  lang     = "it"
  enabled  = false
  schedule = "56 2 * * *"
  domains  = ["www.repubblica.it"]
  start_urls = [
    "https://www.repubblica.it/rss/homepage/rss2.0.xml",
    "https://www.repubblica.it/rss/politica/rss2.0.xml",
    "https://www.repubblica.it/rss/cronaca/rss2.0.xml",
    "https://www.repubblica.it/rss/esteri/rss2.0.xml",
  ]

  rule {
    id            = "feeds"
    allow         = ["^/rss/[a-z/-]+/rss2\\.0\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9/-]+/\\d{4}/\\d{2}/\\d{2}/news/[a-z0-9_]+-\\d+/(\\?rss)?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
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
        value    = "h1.story__title"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].headline"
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
        value    = ".story__summary"
        priority = 4
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].description"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".story__text p"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].articleBody"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author[*].name"
        priority = 5
      }
      selector {
        kind     = "css"
        value    = ".story__author"
        priority = 4
        transform "replace" {
          pattern = "^di\\s+"
          with    = ""
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].author.name"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].author[*].name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "time.story__date@datetime"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].datePublished"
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
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].dateModified"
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
