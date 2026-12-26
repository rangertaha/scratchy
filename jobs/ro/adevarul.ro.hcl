job "adevarul.ro" {
  title      = "Adevărul"
  lang       = "ro"
  enabled    = false
  schedule   = "9 2 * * *"
  domains    = ["adevarul.ro"]
  start_urls = ["https://adevarul.ro/rss/index", "https://adevarul.ro/ultimele-stiri", "https://adevarul.ro/"]

  rule {
    id            = "feed"
    hosts         = ["adevarul.ro"]
    allow         = ["^/rss(/[a-z-]+)*$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    hosts         = ["adevarul.ro"]
    allow         = ["^/[a-z0-9/-]+-\\d{6,}\\.html$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id    = "sections"
    hosts = ["adevarul.ro"]
    allow = [
      "^/$",
      "^/ultimele-stiri$",
      "^/(stiri-interne|stiri-externe|politica|economie|stiri-locale|securitate-si-aparare)(/[a-z-]+)?$",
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
        value    = "article main > p"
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
        value    = "$[?@.headline].author[*].name"
        priority = 10
        transform "trim" {
        }
      }
      selector {
        kind     = "css"
        value    = "div.authors a[rel=\"author\"]"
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
        value    = "div.published time@datetime"
        priority = 10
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
        value    = "div.updated time@datetime"
        priority = 10
        transform "date" {
        }
      }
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
