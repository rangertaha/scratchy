job "clarin.com" {
  title    = "Clarín"
  lang     = "es"
  schedule = "40 18 * * *"
  domains  = ["www.clarin.com"]
  start_urls = [
    "https://www.clarin.com/rss/lo-ultimo/",
    "https://www.clarin.com/rss/politica/",
    "https://www.clarin.com/rss/economia/",
    "https://www.clarin.com/rss/sociedad/",
    "https://www.clarin.com/rss/mundo/",
    "https://www.clarin.com/rss/policiales/",
  ]

  rule {
    id            = "feeds"
    allow         = ["^/rss/"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+(/[a-z0-9-]+)*/[^/?#]+_0_[A-Za-z0-9]+\\.html$"]
    deny          = ["^/brandstudio/"]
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
        value    = "h1.storyTitle"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='LiveBlogPosting' || @['@type'][?@=='LiveBlogPosting'])].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property=\"og:title\"]@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='LiveBlogPosting' || @['@type'][?@=='LiveBlogPosting'])].description"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property=\"og:description\"]@content"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[name=\"description\"]@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".container-text p"
        priority = 3
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='LiveBlogPosting' || @['@type'][?@=='LiveBlogPosting'])].articleBody"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".list-authors.speakable-author .author-info > div"
        priority = 3
        transform "replace" {
          pattern = "\\s+"
          with    = " "
        }
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='LiveBlogPosting' || @['@type'][?@=='LiveBlogPosting'])].author[*].name"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='LiveBlogPosting' || @['@type'][?@=='LiveBlogPosting'])].author.name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name=\"author\"]@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "time.createDate@datetime"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='LiveBlogPosting' || @['@type'][?@=='LiveBlogPosting'])].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property=\"article:published_time\"]@content"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='LiveBlogPosting' || @['@type'][?@=='LiveBlogPosting'])].dateModified"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property=\"article:modified_time\"]@content"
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
