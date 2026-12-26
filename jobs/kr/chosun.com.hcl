job "chosun.com" {
  title      = "The Chosun Ilbo"
  lang       = "ko"
  schedule   = "19 6 * * *"
  domains    = ["www.chosun.com"]
  start_urls = ["https://www.chosun.com/arc/outboundfeeds/rss/?outputType=xml"]

  rule {
    id            = "articles"
    allow         = ["^/[a-z_-]+/[a-z0-9_-]+/\\d{4}/\\d{2}/\\d{2}/[A-Z0-9]+/$"]
    deny          = ["^/(jp|cn|english)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "feed"
    allow         = ["^/arc/outboundfeeds/rss/"]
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
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle' || @['@type']=='AnalysisNewsArticle' || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='NewsArticle'])].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
      selector {
        kind  = "attr"
        value = "meta[name='twitter:title']@content"
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 1
      }
      selector {
        kind  = "attr"
        value = "meta[name='description']@content"
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "regex"
        value    = "\\{\"_id\":\"[A-Z0-9]{26}\",\"content\":\"((?:[^\"\\\\]|\\\\.)+)\",\"type\":\"text\"\\}"
        priority = 2
        transform "strip_html" {
        }
        transform "trim" {
        }
      }
      selector {
        kind  = "jsonld"
        value = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle' || @['@type']=='AnalysisNewsArticle' || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='NewsArticle'])].articleBody"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle' || @['@type']=='AnalysisNewsArticle' || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='NewsArticle'])].author.name"
        priority = 1
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle' || @['@type']=='AnalysisNewsArticle' || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='NewsArticle'])].author[?(@['@type']=='Person' || @['@type']=='Organization')].name"
        priority = 1
      }
      selector {
        kind  = "attr"
        value = "meta[name='author']@content"
      }
      selector {
        kind  = "attr"
        value = "meta[property='article:author']@content"
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle' || @['@type']=='AnalysisNewsArticle' || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='NewsArticle'])].datePublished"
        priority = 2
        transform "date" {
          timezone = "+09:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
          timezone = "+09:00"
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle' || @['@type']=='AnalysisNewsArticle' || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='NewsArticle'])].dateModified"
        priority = 2
        transform "date" {
          timezone = "+09:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
          timezone = "+09:00"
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
