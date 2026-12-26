job "politiken.dk" {
  title       = "Politiken"
  description = "Danish daily Politiken: news articles"
  lang        = "da"
  enabled     = false
  schedule    = "9 11 * * *"
  domains     = ["politiken.dk"]
  start_urls  = ["https://politiken.dk/rss/senestenyt.rss", "https://politiken.dk/"]

  rule {
    id            = "articles"
    hosts         = ["politiken.dk"]
    allow         = ["^/[a-z_]+(/[a-z_]+)*/art\\d+/[^/?#]+$"]
    deny          = ["^/(shorts|podcast|live|tag|shop|om_politiken)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id    = "sections"
    hosts = ["politiken.dk"]
    allow = [
      "^/$",
      "^/(nyheder|danmark|internationalt|kultur|indland|udland|erhverv|klima|danmark/politik|danmark/oekonomi)/$",
    ]
    content_types = ["html"]
  }

  rule {
    id            = "feed"
    hosts         = ["politiken.dk"]
    allow         = ["^/rss/[a-z_]+\\.rss$"]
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
        value    = "h1.font-serif-header-64"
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
        value    = "p.tagline"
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
        value    = "#js-article-body div[class*='font-serif-body-20'] > p"
        priority = 3
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "#js-article-body a[href^='/person/'] p.font-750"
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
        value    = "#js-article-body time[itemprop='published']@datetime"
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
        value = "#js-article-body time[itemprop='published']@datetime"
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
