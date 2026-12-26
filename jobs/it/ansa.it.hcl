job "ansa.it" {
  title    = "ANSA"
  lang     = "it"
  enabled  = false
  schedule = "59 23 * * *"
  domains  = ["www.ansa.it"]
  start_urls = [
    "https://www.ansa.it/sito/notizie/topnews/topnews_rss.xml",
    "https://www.ansa.it/sito/notizie/cronaca/cronaca_rss.xml",
    "https://www.ansa.it/sito/notizie/politica/politica_rss.xml",
    "https://www.ansa.it/sito/notizie/mondo/mondo_rss.xml",
  ]

  rule {
    id            = "feeds"
    allow         = ["^/sito/notizie/[a-z/]+_rss\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id = "articles"
    allow = [
      "^/[a-z_/]+/\\d{4}/\\d{2}/\\d{2}/[a-z0-9-]+_[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\\.html$",
    ]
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
        value    = "h1.post-single-title"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[itemprop='description']@content"
        priority = 4
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle' || @['@type']=='Article' || @['@type']=='ReportageNewsArticle')].description"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".post-single-text p:not(.article-copyright)"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = "article p"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".post-single-meta .author"
        priority = 3
        transform "replace" {
          pattern = "^\\s*di\\s+"
          with    = ""
        }
        transform "replace" {
          pattern = "\\s+e\\s+"
          with    = ","
        }
        transform "split" {
          on = ","
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[itemprop='author']@content"
        priority = 2
        transform "replace" {
          pattern = "^\\s*di\\s+"
          with    = ""
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[name='Author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[itemprop='datePublished']@content"
        priority = 2
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[itemprop='dateModified']@content"
        priority = 2
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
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
