job "iltalehti.fi" {
  title       = "Iltalehti"
  description = "Finnish daily Iltalehti: news articles"
  lang        = "fi"
  enabled     = false
  schedule    = "44 12 * * *"
  domains     = ["www.iltalehti.fi"]
  start_urls = [
    "https://www.iltalehti.fi/rss/uutiset.xml",
    "https://www.iltalehti.fi/rss/kotimaa.xml",
    "https://www.iltalehti.fi/rss/ulkomaat.xml",
    "https://www.iltalehti.fi/rss/politiikka.xml",
  ]

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+/a/[0-9a-f-]{36}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/$", "^/(uutiset|kotimaa|ulkomaat|politiikka|talous)$"]
    content_types = ["html"]
  }

  rule {
    id            = "feed"
    allow         = ["^/rss/[a-z]+\\.xml$"]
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
        value    = "h1.article-headline"
        priority = 3
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].headline"
        priority = 2
        transform "trim" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "description" {
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].description"
        priority = 2
        transform "trim" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 1
        transform "trim" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".article-body p.paragraph"
        priority = 3
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".article-authors .author-name"
        priority = 3
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].author[*].name"
        priority = 2
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].author.name"
        priority = 2
        transform "trim" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
        transform "trim" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:author']@content"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = ".article-time meta[itemprop='datePublished']@content"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].datePublished"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[name='article:published_time']@content"
        priority = 1
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = ".article-time meta[itemprop='dateModified']@content"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].dateModified"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[name='article:modified_time']@content"
        priority = 1
      }
      selector {
        kind  = "attr"
        value = ".article-time meta[itemprop='datePublished']@content"
        transform "date" {
        }
      }
      selector {
        kind  = "attr"
        value = "meta[property='article:published_time']@content"
      }
      selector {
        kind  = "attr"
        value = "meta[name='article:published_time']@content"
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
