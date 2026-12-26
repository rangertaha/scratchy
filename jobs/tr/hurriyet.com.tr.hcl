job "hurriyet.com.tr" {
  title      = "Hürriyet"
  lang       = "tr"
  enabled    = false
  schedule   = "28 20 * * *"
  domains    = ["www.hurriyet.com.tr"]
  start_urls = ["https://www.hurriyet.com.tr/rss/anasayfa", "https://www.hurriyet.com.tr/rss/gundem"]

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9-]+(/[a-z0-9-]+)?/[a-z0-9-]+-\\d{7,}/?$"]
    deny          = ["^/(video|galeri|advertorial|resmi-ilanlar)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "feeds"
    allow         = ["^/rss/[a-z-]+$"]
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
        value    = "h1.news-detail-title"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].headline"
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
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].description"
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
        kind  = "css"
        value = ".news-content > p, .author-content > p"
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".news-profile__account--editorname"
        priority = 3
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].author..name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@['@type']=='NewsArticle')].dateModified"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "css"
        value    = ".news-detail-text time"
        priority = 1
        then {
          kind  = "attr"
          value = "datetime"
        }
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
