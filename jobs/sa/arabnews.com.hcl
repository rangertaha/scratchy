job "arabnews.com" {
  title      = "Arab News"
  lang       = "en"
  enabled    = false
  schedule   = "35 1 * * *"
  domains    = ["www.arabnews.com"]
  start_urls = ["https://www.arabnews.com/rss.xml"]

  rule {
    id            = "articles"
    allow         = ["^(/[a-z0-9-]+)+-\\d{6,}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "feed"
    allow         = ["^/rss\\.xml$"]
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
        value    = "main h1"
        priority = 3
      }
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
        kind     = "css"
        value    = "div.article-body > p"
        priority = 2
      }
      selector {
        kind  = "jsonld"
        value = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle' || @['@type']=='AnalysisNewsArticle' || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='NewsArticle'])].articleBody"
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "aside.entry-aside-info span.entry-author-name"
        priority = 2
      }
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
          timezone = "+03:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
          timezone = "+03:00"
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
          timezone = "+03:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
          timezone = "+03:00"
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
