job "index.hr" {
  title      = "Index.hr"
  lang       = "hr"
  enabled    = false
  schedule   = "39 4 * * *"
  domains    = ["www.index.hr"]
  start_urls = ["https://www.index.hr/rss", "https://www.index.hr/", "https://www.index.hr/vijesti"]

  rule {
    id            = "kx0lqnk4fi"
    allow         = ["^/rss$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z]+/clanak/[a-z0-9-]+/\\d+(\\.aspx)?(\\?index_ref=[a-z0-9_]+)?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "kehc9tq0po"
    allow         = ["^/$", "^/(vijesti|sport|magazin)$"]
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
        value    = "h1.js-main-title"
        priority = 3
        transform "trim" {
        }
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
        value    = ".text > p"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".author-holder .author-name"
        priority = 5
        transform "replace" {
          pattern = "\\s*\\|[\\s\\S]*$"
          with    = ""
        }
        transform "trim" {
        }
      }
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
