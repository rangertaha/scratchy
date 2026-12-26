job "yle.fi" {
  title       = "Yle Uutiset"
  description = "Finnish public broadcaster Yle: news articles"
  lang        = "fi"
  enabled     = false
  schedule    = "40 2 * * *"
  domains     = ["yle.fi"]
  start_urls  = ["https://yle.fi/rss/uutiset/paauutiset", "https://yle.fi/uutiset", "https://yle.fi/tuoreimmat"]

  rule {
    id            = "articles"
    hosts         = ["yle.fi"]
    allow         = ["^/a/\\d+-\\d+(\\?origin=rss)?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["yle.fi"]
    allow         = ["^/(uutiset|tuoreimmat)$"]
    content_types = ["html"]
  }

  rule {
    id            = "feed"
    hosts         = ["yle.fi"]
    allow         = ["^/rss/uutiset/[a-z]+$"]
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
        value    = "h1.yle__article__heading"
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
        kind     = "css"
        value    = ".yle__article__header p"
        priority = 3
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
        value    = ".yle__article__content p.yle__article__paragraph"
        priority = 3
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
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
        value    = "time.yle__article__date--published@datetime"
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
        value    = "time.yle__article__date--modified@datetime"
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
        value = "time.yle__article__date--published@datetime"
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
