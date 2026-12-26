job "index.hu" {
  title    = "Index"
  lang     = "hu"
  enabled  = false
  schedule = "48 4 * * *"
  domains  = ["index.hu", "daemon.indapass.hu"]
  start_urls = [
    "https://index.hu/24ora/",
    "https://index.hu/belfold/",
    "https://index.hu/kulfold/",
    "https://index.hu/gazdasag/",
  ]

  rule {
    id            = "articles"
    hosts         = ["index.hu"]
    allow         = ["^/[a-z0-9_-]+/(?:[a-z0-9_-]+/)?\\d{4}/\\d{2}/\\d{2}/[^/?#]+/?$"]
    deny          = ["/mindekozben/poszt/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["index.hu"]
    allow         = ["^/(?:24ora|belfold|kulfold|gazdasag|tech|sport|kultur|velemeny)/?$"]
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
        value    = ".content-title h1"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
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
        kind     = "css"
        value    = ".lead"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".cikk-torzs > p"
        priority = 3
      }
      selector {
        kind     = "css"
        value    = ".pp-cikk-torzs .text > p"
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
        value    = ".szerzok_container a[rel='author']"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$..author..name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..datePublished"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 2
        transform "replace" {
          pattern = "^1970-01-01.*$"
          with    = ""
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 1
        transform "replace" {
          pattern = "^1970-01-01.*$"
          with    = ""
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
