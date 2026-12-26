job "uol.com.br" {
  title    = "Folha de S.Paulo"
  lang     = "pt"
  enabled  = false
  schedule = "55 3 * * *"
  domains  = ["www1.folha.uol.com.br"]
  start_urls = [
    "https://www1.folha.uol.com.br/ultimas-noticias/",
    "https://www1.folha.uol.com.br/poder/",
    "https://www1.folha.uol.com.br/mercado/",
    "https://www1.folha.uol.com.br/cotidiano/",
    "https://www1.folha.uol.com.br/mundo/",
  ]

  rule {
    id            = "articles"
    hosts         = ["www1.folha.uol.com.br"]
    allow         = ["^/[a-z0-9-]+(/[a-z0-9-]+)*/\\d{4}/\\d{2}/[a-z0-9-]+\\.shtml$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id    = "sections"
    hosts = ["www1.folha.uol.com.br"]
    allow = [
      "^/(ultimas-noticias|poder|mercado|cotidiano|mundo|esporte|ilustrada|ciencia|equilibrioesaude|educacao|ambiente|opiniao|tec)/$",
    ]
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
        value    = "h1.c-content-head__title"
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
        value    = ".c-news__body > p"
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
        value    = ".c-signature__author"
        priority = 1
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
        value    = "time.c-more-options__published-date@datetime"
        priority = 3
        transform "date" {
          format   = "%Y-%m-%d %H:%M:%S"
          timezone = "-03:00"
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
        kind     = "attr"
        value    = "meta[property=\"article:modified_time\"]@content"
        priority = 3
        transform "date" {
          format   = "%Y-%m-%d %H:%M:%S"
          timezone = "-03:00"
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='LiveBlogPosting' || @['@type'][?@=='LiveBlogPosting'])].dateModified"
        priority = 2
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
