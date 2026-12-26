job "delo.si" {
  title      = "Delo"
  lang       = "sl"
  schedule   = "1 17 * * *"
  domains    = ["www.delo.si"]
  start_urls = ["https://www.delo.si/rss", "https://www.delo.si/novice"]

  rule {
    id            = "feed"
    allow         = ["^/rss$"]
    content_types = ["xml"]
  }

  rule {
    id = "articles"
    allow = [
      "^/(novice|sport|mnenja|magazin|kultura|gospodarstvo|lokalno|nedelo|svet-kapitala|polet|ona|chefi)/[a-z0-9-]+/[a-z0-9-]*-[a-z0-9-]+/?$",
      "^/nedelo/[a-z0-9-]+-[a-z0-9-]+-[a-z0-9-]+/?$",
    ]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/$", "^/(novice|sport|gospodarstvo|kultura|lokalno)(/[a-z-]+)?/?$"]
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
        value    = "h1.article_title"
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
        value    = "div.article_subtitle, div.article_body p"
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
        value    = "div.authors_names .link"
        priority = 10
        transform "trim" {
        }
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
          format = "%Y-%m-%dT%H:%M:%S%z"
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
        kind     = "jsonld"
        value    = "$[?@.headline].dateModified"
        priority = 10
        transform "date" {
          format = "%Y-%m-%dT%H:%M:%S%z"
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
