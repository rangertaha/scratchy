job "sigmalive.com" {
  title    = "Sigmalive"
  lang     = "el"
  enabled  = false
  schedule = "16 22 * * *"
  domains  = ["www.sigmalive.com"]
  start_urls = [
    "https://www.sigmalive.com/rss",
    "https://www.sigmalive.com/",
    "https://www.sigmalive.com/news/local",
  ]

  rule {
    id            = "z3nh0w11c2"
    allow         = ["^/rss$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/news/[a-z_-]+/\\d+/[a-z0-9-]+$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "uaotasm4xw"
    allow         = ["^/$", "^/news/(local|international|greece|politics|scitech|opinions_sigmalive|perierga)$"]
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
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$..description"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "div.post-content > p"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$..author[*].name"
        priority = 4
      }
      selector {
        kind     = "jsonld"
        value    = "$..author.name"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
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
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "replace" {
          pattern = "(\\.\\d+)?Z$"
          with    = ""
        }
        transform "date" {
          format   = "%Y-%m-%dT%H:%M:%S"
          timezone = "+02:00"
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 1
        transform "replace" {
          pattern = "(\\.\\d+)?Z$"
          with    = ""
        }
        transform "date" {
          format   = "%Y-%m-%dT%H:%M:%S"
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
