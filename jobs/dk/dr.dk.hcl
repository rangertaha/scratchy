job "dr.dk" {
  title       = "DR Nyheder"
  description = "Danish public broadcaster DR: news articles"
  lang        = "da"
  schedule    = "41 12 * * *"
  domains     = ["www.dr.dk"]
  start_urls = [
    "https://www.dr.dk/",
    "https://www.dr.dk/nyheder/indland",
    "https://www.dr.dk/nyheder/udland",
    "https://www.dr.dk/nyheder/politik",
    "https://www.dr.dk/nyheder/penge",
  ]

  rule {
    id            = "articles"
    allow         = ["^/nyheder/[a-z-]+(/[a-z0-9-]+)?/[a-z0-9]+(-[a-z0-9]+){3,}$"]
    deny          = ["/live-", "/reels/", "/seneste-"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/$", "^/nyheder/(indland|udland|politik|penge|kultur|seneste|viden)$"]
    content_types = ["html"]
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
        value    = "h1.hydra-article-title__heading"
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
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 2
        transform "trim" {
        }
      }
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
        value    = "p.hydra-article-body-paragraph"
        priority = 3
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".dre-byline [itemprop='author'] [itemprop='name']"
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
        value    = "time[itemprop~='datePublished']@datetime"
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
        value    = "time[itemprop~='dateModified']@datetime"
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
        value = "time[itemprop~='datePublished']@datetime"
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
