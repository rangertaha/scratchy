job "postimees.ee" {
  title       = "Postimees"
  description = "Estonian daily Postimees: news articles"
  lang        = "et"
  enabled     = false
  schedule    = "48 2 * * *"
  domains     = ["www.postimees.ee", "maailm.postimees.ee", "majandus.postimees.ee", "arvamus.postimees.ee"]
  start_urls  = ["https://www.postimees.ee/rss", "https://www.postimees.ee/"]

  rule {
    id            = "articles"
    hosts         = ["www.postimees.ee", "maailm.postimees.ee", "majandus.postimees.ee", "arvamus.postimees.ee"]
    allow         = ["^/\\d{6,}/[a-z0-9-]+$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["www.postimees.ee", "maailm.postimees.ee", "majandus.postimees.ee", "arvamus.postimees.ee"]
    allow         = ["^/$", "^/section/\\d+/[a-z0-9-]+$"]
    content_types = ["html"]
  }

  rule {
    id            = "feed"
    hosts         = ["www.postimees.ee"]
    allow         = ["^/rss$"]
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
        value    = ".article-body__item--lead p"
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
        value    = ".article-body__item--htmlElement:not(.article-body__item--lead) p"
        priority = 3
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".authors .author__name"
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
        value = "meta[property='article:published_time']@content"
      }
      selector {
        kind  = "attr"
        value = "meta[name='article:published_time']@content"
      }
    }
  }

  settings {
    page_limit  = 50
    depth_limit = 2
    delay       = "60s"
    per_host    = 1
  }
}
