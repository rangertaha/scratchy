job "rtvslo.si" {
  title    = "RTV SLO"
  lang     = "sl"
  enabled  = false
  schedule = "51 21 * * *"
  domains  = ["www.rtvslo.si", "img.rtvslo.si"]
  start_urls = [
    "https://img.rtvslo.si/feeds/00.xml",
    "https://www.rtvslo.si/",
    "https://www.rtvslo.si/slovenija",
    "https://www.rtvslo.si/svet",
  ]

  rule {
    id            = "feed"
    hosts         = ["img.rtvslo.si"]
    allow         = ["^/feeds/\\d+\\.xml$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    hosts         = ["www.rtvslo.si"]
    allow         = ["^/[a-z0-9-]+(/[a-z0-9-]+){1,3}/\\d{5,}$"]
    deny          = ["^/(tv|radio|uporaba|rtv)/"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id    = "sections"
    hosts = ["www.rtvslo.si"]
    allow = [
      "^/$",
      "^/(slovenija|svet|gospodarstvo|sport|kultura|zabava-in-slog|okolje|znanost-in-tehnologija|lokalne-novice)(/[a-z-]+)?$",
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
        value    = "header.article-header h1"
        priority = 10
        transform "trim" {
        }
      }
      selector {
        kind     = "css"
        value    = "h1"
        priority = 9
        transform "trim" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property=\"og:title\"]@content"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name=\"twitter:title\"]@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property=\"og:description\"]@content"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name=\"description\"]@content"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].description"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "header.article-header p.lead, article.article > p"
        priority = 10
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].articleBody"
        priority = 1
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].author.name"
        priority = 10
      }
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].author[*].name"
        priority = 9
      }
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].author.name"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].author[*].name"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name=\"author\"]@content"
        priority = 1
      }
      selector {
        kind     = "attr"
        value    = "meta[property=\"article:author\"]@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].datePublished"
        priority = 10
        transform "date" {
          format   = "%Y-%m-%d %H:%M:%S"
          timezone = "+01:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property=\"article:published_time\"]@content"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "time@datetime"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].dateModified"
        priority = 10
        transform "date" {
          format   = "%Y-%m-%d %H:%M:%S"
          timezone = "+01:00"
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property=\"article:modified_time\"]@content"
        priority = 3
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
