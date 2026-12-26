job "vecernji.hr" {
  title    = "Večernji list"
  lang     = "hr"
  enabled  = false
  schedule = "30 21 * * *"
  domains  = ["www.vecernji.hr"]
  start_urls = [
    "https://www.vecernji.hr/feeds/latest",
    "https://www.vecernji.hr/najnovije-vijesti",
    "https://www.vecernji.hr/",
  ]

  rule {
    id            = "mjcyyl3np3"
    allow         = ["^/feeds/latest$"]
    content_types = ["xml"]
  }

  rule {
    id = "articles"
    allow = [
      "^/(vijesti|sport|showbiz|lifestyle|kultura|biznis|premium|techsci|auti|zagreb|svijet|hrvatska)/[a-z0-9-]+-\\d{5,}$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "v8vybrln2s"
    allow         = ["^/$", "^/(najnovije-vijesti|vijesti|sport|showbiz|lifestyle|kultura|biznis)$"]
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
        value    = "h1.single-article__title"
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
        value    = "div.text--large > p, div.js-bannerInArticleWrap > p"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = ".author__name"
        priority = 5
        transform "replace" {
          pattern = "^Autor\\s+"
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
