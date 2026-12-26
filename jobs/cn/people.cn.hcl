job "people.cn" {
  title    = "People's Daily Online (English)"
  lang     = "en"
  enabled  = false
  schedule = "20 20 * * *"
  domains  = ["en.people.cn"]
  start_urls = [
    "http://en.people.cn/",
    "http://en.people.cn/90785/index.html",
    "http://en.people.cn/90777/index.html",
  ]

  rule {
    id            = "articles"
    hosts         = ["en.people.cn"]
    allow         = ["^/n3/\\d{4}/\\d{4}/c\\d+-\\d+\\.html$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    hosts         = ["en.people.cn"]
    allow         = ["^/(index\\.html)?$", "^/(\\d+|business)(/\\d+)?/index\\.html$"]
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
        value    = ".d2txtCon h1"
        priority = 10
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
      selector {
        kind     = "jsonld"
        value    = "$..headline"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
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
        value    = ".d2txtCon > p:not([align])"
        priority = 10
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
        value    = ".d2txtCon .origin"
        priority = 10
        transform "replace" {
          pattern = "(?s)^\\s*(.*?)\\s*\\d{1,2}:\\d{2},.*$"
          with    = "$1"
        }
        transform "replace" {
          pattern = "^\\((.*)\\)$"
          with    = "$1"
        }
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "css"
        value    = ".d2txtCon .origin span"
        priority = 10
        transform "date" {
          format   = "%H:%M, %B %d, %Y"
          timezone = "+08:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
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
        priority = 1
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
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
