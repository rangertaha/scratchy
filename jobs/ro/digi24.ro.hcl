job "digi24.ro" {
  title    = "Digi24"
  lang     = "ro"
  schedule = "49 14 * * *"
  domains  = ["www.digi24.ro"]
  start_urls = [
    "https://www.digi24.ro/rss/stiri/actualitate",
    "https://www.digi24.ro/stiri/actualitate",
    "https://www.digi24.ro/stiri/externe",
    "https://www.digi24.ro/stiri/economie",
  ]

  rule {
    id            = "feed"
    allow         = ["^/rss(/[a-z-]+)*$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/(stiri|magazin|meteo)/[a-z0-9/-]+-\\d{5,}$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/stiri(/[a-z-]+){0,2}(\\?p=\\d+)?$", "^/ultimele-stiri$"]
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
        kind     = "attr"
        value    = "meta[property=\"og:title\"]@content"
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
        value    = "div.entry > p:not(:has(a[href^=\"/autor/\"]))"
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
        kind     = "css"
        value    = "div.entry a[href^=\"/autor/\"]"
        priority = 10
        transform "trim" {
        }
      }
      selector {
        kind     = "css"
        value    = "a[href^=\"/autor/\"]"
        priority = 9
        transform "trim" {
        }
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
        kind     = "attr"
        value    = "meta[name=\"publish-date\"]@content"
        priority = 10
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "article time@datetime"
        priority = 9
        transform "date" {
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
        kind     = "jsonld"
        value    = "$[?@.headline].datePublished"
        priority = 2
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
        kind     = "attr"
        value    = "meta[property=\"article:modified_time\"]@content"
        priority = 3
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$[?@.headline].dateModified"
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
