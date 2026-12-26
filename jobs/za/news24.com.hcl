job "news24.com" {
  title    = "News24"
  lang     = "en"
  enabled  = false
  schedule = "43 19 * * *"
  domains  = ["www.news24.com"]
  start_urls = [
    "https://www.news24.com/southafrica/news",
    "https://www.news24.com/politics",
    "https://www.news24.com/business",
  ]

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9/-]+-\\d{8}-\\d{4}$"]
    deny          = ["^/brandstory/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/(southafrica/news|southafrica/crime-and-courts|politics|business|world)$"]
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
        value    = "h1.article__title"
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
        value    = "div.article__body > p"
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
        value    = "div.article__author"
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
          timezone = "+02:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
          timezone = "+02:00"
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
          timezone = "+02:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
          timezone = "+02:00"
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
